//! A terminal of its own for a step that asks for one (`tty: true`).
//!
//! A step normally writes into pipes, and some tools do less when they see
//! one: `expo start` leaves out its QR code. This gives such a command a
//! pseudo-terminal for its output instead, whose other end is read the way the
//! pipes are.
//!
//! Its input stays empty, and the terminal isn't made its controlling one, so
//! a tool that asks a question sees end-of-file as it does in any other step,
//! rather than waiting for keys nobody can press.

use std::ffi::{CStr, OsStr};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Mutex;
use std::task::{Context, Poll, ready};

use tokio::io::unix::AsyncFd;
use tokio::io::{AsyncRead, Interest, ReadBuf};

/// The size the command is told. Fixed, because the same output is shown in
/// panes of every width; wide enough for tables, and for a QR code.
const COLUMNS: u16 = 100;
const ROWS: u16 = 40;

/// Our end of the terminal: what the command prints, as it prints it.
pub struct Output(AsyncFd<File>);

/// Open a terminal. The first is ours to read, the second the command's to
/// write to; ours sees its end once every copy of the other is closed.
///
/// Not `openpty`, which leaves both open to whatever is started before they
/// can be marked close-on-exec. Another step starting at that moment would
/// hold this one's terminal open for as long as it ran. `File` opens them
/// marked.
pub fn open() -> io::Result<(Output, OwnedFd)> {
    let ours = File::options()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
        .open("/dev/ptmx")?;
    let theirs = File::options()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY)
        .open(other_end(&ours)?)?;
    let size = libc::winsize {
        ws_row: ROWS,
        ws_col: COLUMNS,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: the fd is open, and `size` is what this request reads.
    check(unsafe { libc::ioctl(theirs.as_raw_fd(), libc::TIOCSWINSZ as _, &size) })?;
    // Only ever read, so only reading is asked for.
    // SAFETY: it owns `ours`, which stays open, and the same fd, until dropped.
    let ours = unsafe { AsyncFd::register_with_interest(ours, Interest::READABLE)? };
    Ok((Output(ours), theirs.into()))
}

/// Where the command's end of `ours` is, made ready to open.
fn other_end(ours: &File) -> io::Result<PathBuf> {
    // `ptsname` answers in a buffer every caller shares, and `ptsname_r` isn't
    // everywhere.
    static NAME: Mutex<()> = Mutex::new(());
    let _held = NAME.lock().unwrap_or_else(|e| e.into_inner());
    let fd = ours.as_raw_fd();
    // SAFETY: the fd is open. The name is copied out before the lock goes, and
    // nothing else here calls `ptsname`.
    unsafe {
        check(libc::grantpt(fd))?;
        check(libc::unlockpt(fd))?;
        let name = libc::ptsname(fd);
        match name.is_null() {
            true => Err(io::Error::last_os_error()),
            false => Ok(OsStr::from_bytes(CStr::from_ptr(name).to_bytes()).into()),
        }
    }
}

fn check(rc: libc::c_int) -> io::Result<()> {
    match rc {
        -1 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

impl AsyncRead for Output {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        loop {
            let mut guard = ready!(self.0.poll_read_ready(cx))?;
            let read = guard.try_io(|fd| {
                let free = buf.initialize_unfilled();
                // SAFETY: `free` is `free.len()` writable bytes.
                let n = unsafe { libc::read(fd.as_raw_fd(), free.as_mut_ptr().cast(), free.len()) };
                match usize::try_from(n) {
                    Ok(n) => Ok(n),
                    Err(_) => Err(io::Error::last_os_error()),
                }
            });
            match read {
                Ok(Ok(n)) => {
                    buf.advance(n);
                    return Poll::Ready(Ok(()));
                }
                // How Linux says the other end is closed.
                Ok(Err(e)) if e.raw_os_error() == Some(libc::EIO) => return Poll::Ready(Ok(())),
                Ok(Err(e)) if e.kind() == io::ErrorKind::Interrupted => {}
                Ok(Err(e)) => return Poll::Ready(Err(e)),
                Err(_would_block) => {}
            }
        }
    }
}

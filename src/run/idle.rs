//! Which running steps are idle, so they can stop holding a place in the
//! scheduler's limit.
//!
//! The limit is there to keep a run from starting more work than the machine
//! has cores for. A dev server that is up and waiting for requests isn't work,
//! but it never finishes either, so counting it means a run with as many
//! servers as cores never starts anything else. Rather than ask for each one
//! to be labelled, the engine measures: a step whose processes have used next
//! to no CPU for a few seconds isn't counted until they do again.
//!
//! Only steps that are running a command can be measured. A built-in transfer
//! has no process of its own and always counts, as does every step on a
//! platform (or a sandbox) where the process table can't be read.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// How often the process table is read, and only while a step is waiting.
pub const SAMPLE_EVERY: Duration = Duration::from_secs(1);

/// How long a step has to have been idle for.
const WINDOW: Duration = Duration::from_secs(3);

/// The share of one core below which a step is idle. Not zero: a dev server
/// watching its files, or polling for changes, always uses a little.
const IDLE_BELOW: f64 = 0.10;

/// The pid of the command a step is running, or 0 between commands.
pub type Command = Arc<AtomicU32>;

tokio::task_local! {
    static COMMAND: Command;
}

/// Run a step's action with `command` following whichever process it starts.
pub async fn following<F: Future>(command: Command, action: F) -> F::Output {
    COMMAND.scope(command, action).await
}

/// Say that the current step's command is process `pid`, until the returned
/// guard is dropped. Outside a step, nothing is listening.
pub fn started(pid: Option<u32>) -> Started {
    let command = COMMAND.try_with(Arc::clone).ok();
    if let (Some(command), Some(pid)) = (&command, pid) {
        command.store(pid, Ordering::Relaxed);
    }
    Started(command)
}

pub struct Started(Option<Command>);

impl Drop for Started {
    fn drop(&mut self) {
        if let Some(command) = &self.0 {
            command.store(0, Ordering::Relaxed);
        }
    }
}

/// One process, as the operating system lists it.
#[derive(Debug, Clone, Copy)]
struct Process {
    pid: u32,
    parent: u32,
    /// Its process group, where there are such things.
    group: u32,
    /// CPU time it has used since it started.
    cpu: Duration,
}

/// Each of `roots`, with every process under it and the CPU time each has used.
type Usage = HashMap<u32, HashMap<u32, Duration>>;

/// Read the process table. Empty when it can't be read.
fn usage(roots: &[u32]) -> Usage {
    let table = processes();
    let mut children: HashMap<u32, Vec<&Process>> = HashMap::new();
    for process in &table {
        children.entry(process.parent).or_default().push(process);
    }
    let mut usage = Usage::new();
    for &root in roots {
        let mut tree: HashMap<u32, Duration> = table
            .iter()
            // The group catches what was orphaned: its parent has exited, but
            // the step's shell led the group it was started in.
            .filter(|p| p.pid == root || p.group == root)
            .map(|p| (p.pid, p.cpu))
            .collect();
        let mut look: Vec<u32> = tree.keys().copied().collect();
        while let Some(pid) = look.pop() {
            for child in children.get(&pid).into_iter().flatten() {
                if tree.insert(child.pid, child.cpu).is_none() {
                    look.push(child.pid);
                }
            }
        }
        if !tree.is_empty() {
            usage.insert(root, tree);
        }
    }
    usage
}

#[derive(Default)]
struct Track {
    root: u32,
    last: HashMap<u32, Duration>,
    /// When each recent sample was taken, and the CPU used since the one
    /// before it.
    used: VecDeque<(Instant, Duration)>,
}

impl Track {
    fn add(&mut self, now: Instant, root: u32, tree: &HashMap<u32, Duration>) {
        let stale = self
            .used
            .back()
            .is_some_and(|(at, _)| now.duration_since(*at) > WINDOW);
        if self.root != root || stale {
            *self = Track::default();
        }
        let spent = match self.used.is_empty() {
            true => Duration::ZERO,
            false => tree
                .iter()
                .map(|(pid, cpu)| {
                    cpu.saturating_sub(self.last.get(pid).copied().unwrap_or_default())
                })
                .sum(),
        };
        self.root = root;
        self.last = tree.clone();
        self.used.push_back((now, spent));
        // Keep just enough to cover the window.
        while self
            .used
            .get(1)
            .is_some_and(|(at, _)| now.duration_since(*at) >= WINDOW)
        {
            self.used.pop_front();
        }
    }

    fn is_idle(&self) -> bool {
        let (Some((from, _)), Some((to, _))) = (self.used.front(), self.used.back()) else {
            return false;
        };
        let over = to.duration_since(*from);
        // What the first sample spent was spent before the window.
        let spent: Duration = self.used.iter().skip(1).map(|(_, spent)| *spent).sum();
        over >= WINDOW && spent.as_secs_f64() < over.as_secs_f64() * IDLE_BELOW
    }
}

/// Follows the CPU use of the steps that are running.
#[derive(Default)]
pub struct Meter {
    tracks: HashMap<String, Track>,
}

impl Meter {
    /// Take a sample of `running`, and say which of them are idle.
    pub async fn sample(&mut self, running: &HashMap<&str, Command>) -> HashSet<String> {
        let roots: Vec<(String, u32)> = running
            .iter()
            .map(|(step, command)| (step.to_string(), command.load(Ordering::Relaxed)))
            .filter(|(_, pid)| *pid != 0)
            .collect();
        let pids: Vec<u32> = roots.iter().map(|(_, pid)| *pid).collect();
        let usage = tokio::task::spawn_blocking(move || usage(&pids))
            .await
            .unwrap_or_default();
        self.record(Instant::now(), &roots, &usage)
    }

    fn record(&mut self, now: Instant, roots: &[(String, u32)], usage: &Usage) -> HashSet<String> {
        self.tracks.retain(|step, _| {
            roots
                .iter()
                .any(|(s, pid)| s == step && usage.contains_key(pid))
        });
        for (step, pid) in roots {
            if let Some(tree) = usage.get(pid) {
                self.tracks
                    .entry(step.clone())
                    .or_default()
                    .add(now, *pid, tree);
            }
        }
        self.tracks
            .iter()
            .filter(|(_, track)| track.is_idle())
            .map(|(step, _)| step.clone())
            .collect()
    }
}

/// `/proc/<pid>/stat`. The time of children it has waited for is included, so
/// a build made of many short commands doesn't slip between two samples.
#[cfg(target_os = "linux")]
fn processes() -> Vec<Process> {
    // SAFETY: `sysconf` only reads a constant.
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64;
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
            // The command is in parentheses and may hold anything, so the
            // fields are counted from its end: state, ppid, pgrp, …
            let fields: Vec<&str> = stat[stat.rfind(')')? + 1..].split_whitespace().collect();
            let used: u64 = fields
                .get(11..15)?
                .iter()
                .filter_map(|f| f.parse::<u64>().ok())
                .sum();
            Some(Process {
                pid,
                parent: fields.get(1)?.parse().ok()?,
                group: fields.get(2)?.parse().ok()?,
                cpu: Duration::from_secs_f64(used as f64 / ticks),
            })
        })
        .collect()
}

/// `ps`, which every other Unix has.
#[cfg(all(unix, not(target_os = "linux")))]
fn processes() -> Vec<Process> {
    std::process::Command::new("ps")
        .args([
            "-A", "-o", "pid=", "-o", "ppid=", "-o", "pgid=", "-o", "time=",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .map(|out| {
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter_map(ps_line)
                .collect()
        })
        .unwrap_or_default()
}

/// `501 1 501 1-02:03:04.56`: pid, parent, group and `[[days-]hours:]mm:ss`.
#[cfg(all(unix, any(test, not(target_os = "linux"))))]
fn ps_line(line: &str) -> Option<Process> {
    let mut fields = line.split_whitespace();
    let mut number = || fields.next()?.parse::<u32>().ok();
    let (pid, parent, group) = (number()?, number()?, number()?);
    let time = fields.next()?;
    let (days, clock) = time.split_once('-').unwrap_or(("0", time));
    let seconds = clock.split(':').try_fold(0.0, |total, part| {
        Some(total * 60.0 + part.parse::<f64>().ok()?)
    })?;
    let total = days.parse::<f64>().ok()? * 86_400.0 + seconds;
    Some(Process {
        pid,
        parent,
        group,
        cpu: Duration::try_from_secs_f64(total).ok()?,
    })
}

#[cfg(windows)]
fn processes() -> Vec<Process> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    // In units of 100 ns. `None` for a process this user may not look at.
    fn cpu(pid: u32) -> Option<Duration> {
        const NONE: FILETIME = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (NONE, NONE, NONE, NONE);
        // SAFETY: the handle is checked before use and closed once, and the
        // four times are ours to write to.
        let ok = unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let ok = GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user);
            CloseHandle(handle);
            ok
        };
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        (ok != 0).then(|| Duration::from_nanos((ticks(kernel) + ticks(user)).saturating_mul(100)))
    }

    let mut found = Vec::new();
    // SAFETY: the snapshot is checked and closed once, and `entry` says how
    // big it is, as the API asks.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            found.push((entry.th32ProcessID, entry.th32ParentProcessID));
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    found
        .into_iter()
        // Pid 0 is the idle process, which is its own parent.
        .filter(|(pid, _)| *pid != 0)
        .filter_map(|(pid, parent)| {
            Some(Process {
                pid,
                parent,
                group: 0,
                cpu: cpu(pid)?,
            })
        })
        .collect()
}

#[cfg(not(any(unix, windows)))]
fn processes() -> Vec<Process> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feed a meter one step's CPU use, a second at a time.
    fn idle_after(per_second_ms: &[u64]) -> bool {
        let mut meter = Meter::default();
        let start = Instant::now();
        let roots = [("web".to_string(), 7)];
        let mut total = 5_000;
        let mut idle = false;
        for (second, ms) in per_second_ms.iter().enumerate() {
            total += ms;
            let tree = HashMap::from([(7, Duration::from_millis(total))]);
            let now = start + Duration::from_secs(second as u64);
            idle = meter
                .record(now, &roots, &Usage::from([(7, tree)]))
                .contains("web");
        }
        idle
    }

    #[test]
    fn a_step_is_idle_once_it_has_been_quiet_for_the_whole_window() {
        assert!(!idle_after(&[0, 0, 0]), "too soon to say");
        assert!(idle_after(&[0, 0, 0, 0]));
        assert!(idle_after(&[0, 20, 20, 20]), "a file watcher ticking over");
        assert!(!idle_after(&[0, 900, 900, 900]), "compiling");
        assert!(idle_after(&[0, 900, 900, 0, 0, 0]), "compiled, then up");
        assert!(!idle_after(&[0, 0, 0, 0, 900]), "busy again");
    }

    #[test]
    fn a_process_that_exits_doesnt_hide_what_the_others_use() {
        let mut meter = Meter::default();
        let start = Instant::now();
        let roots = [("build".to_string(), 1)];
        for second in 0..5u64 {
            // The shell does nothing; each second a different compiler runs.
            let tree = HashMap::from([
                (1, Duration::ZERO),
                (100 + second as u32, Duration::from_millis(500)),
            ]);
            let now = start + Duration::from_secs(second);
            let idle = meter.record(now, &roots, &Usage::from([(1, tree)]));
            assert!(idle.is_empty());
        }
    }

    #[cfg(unix)]
    #[test]
    fn ps_times_are_read_in_every_length() {
        let cpu = |line| ps_line(line).unwrap().cpu.as_secs_f64();
        assert_eq!(cpu("  12     1    12   0:00.25"), 0.25);
        assert_eq!(cpu("12 1 12 01:02:03"), 3723.0);
        assert_eq!(cpu("12 1 12 1-00:00:01"), 86_401.0);
        assert!(ps_line("PID PPID PGID TIME").is_none());
    }

    /// The real process table, on whichever system this runs on: a shell with
    /// a busy child is told from one with a sleeping child.
    #[tokio::test]
    async fn a_busy_command_is_told_from_an_idle_one() {
        let shell = crate::shell::program().unwrap();
        let start = |script: &str| {
            std::process::Command::new(&shell)
                .args(["-c", script])
                .stdin(std::process::Stdio::null())
                .spawn()
                .unwrap()
        };
        let mut idle = start("sleep 12; true");
        let mut busy = start("i=0; while [ $i -lt 100000000 ]; do i=$((i+1)); done");
        let running: HashMap<&str, Command> = HashMap::from([
            ("idle", Arc::new(AtomicU32::new(idle.id()))),
            ("busy", Arc::new(AtomicU32::new(busy.id()))),
        ]);
        let mut meter = Meter::default();
        let mut found = HashSet::new();
        for _ in 0..6 {
            found = meter.sample(&running).await;
            tokio::time::sleep(SAMPLE_EVERY).await;
        }
        let _ = (idle.kill(), idle.wait(), busy.kill(), busy.wait());
        assert_eq!(found, HashSet::from(["idle".to_string()]));
    }
}

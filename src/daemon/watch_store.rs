//! Watch sessions that outlive the daemon.
//!
//! A watch session belongs to the daemon rather than the terminal that started
//! it, but until 0.12.1 it belonged to the daemon *process*: restarting the
//! daemon threw away every session and every line it had captured, which is
//! exactly the log someone was keeping the session around to read.
//!
//! Each session is kept as two files under `~/.ciabatta/watch/sessions/`:
//!
//! * `<id>.json` — the small part: command, label, tags, status, timestamps.
//!   Rewritten whenever it changes.
//! * `<id>.log` — the lines, one JSON object per line, **appended** as they
//!   arrive. A busy session prints thousands of lines a second; rewriting the
//!   whole buffer each time would cost more than the command being watched.
//!   The file is compacted back to the in-memory buffer once it holds twice
//!   the session's line cap, so it stays bounded like the buffer does.
//!
//! Finished sessions expire on the same retention setting as run history
//! (the "Keep run logs" control), applied when the daemon starts. A session
//! is deleted for good when it is discarded from the web app.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::watch::{LogLine, RunStatus};

/// Bumped if the shape changes, so an old record is dropped rather than
/// misread.
const VERSION: u32 = 1;

/// Everything about a session except its lines.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct StoredSession {
    #[serde(default)]
    pub version: u32,
    pub id: u64,
    pub project: String,
    pub command: String,
    #[serde(default)]
    pub label: Option<String>,
    pub created_at: String,
    pub started_at: String,
    pub max_lines: usize,
    #[serde(default)]
    pub tags: Vec<String>,
    pub status: RunStatus,
    /// The id the next line would have had, so line numbers carry on rather
    /// than restart when the buffer had already dropped its oldest lines.
    pub next_seq: u64,
}

/// The session files on disk.
pub struct WatchStore {
    dir: PathBuf,
}

impl WatchStore {
    /// Open (and create) `~/.ciabatta/watch/sessions/`.
    pub fn open() -> Result<Self> {
        Self::open_at(super::state_dir()?.join("watch").join("sessions"))
    }

    /// Open a store in a specific directory — what the tests use to stay out
    /// of the real one.
    pub fn open_at(dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("Failed to create {}", dir.display()))?;
        Ok(Self { dir })
    }

    fn meta_path(&self, id: u64) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn log_path(&self, id: u64) -> PathBuf {
        self.dir.join(format!("{id}.log"))
    }

    /// Write a session's metadata, replacing the earlier copy.
    pub fn save_meta(&self, session: &StoredSession) -> Result<()> {
        let path = self.meta_path(session.id);
        let json = serde_json::to_vec_pretty(session)?;
        std::fs::write(&path, json).with_context(|| format!("Failed to write {}", path.display()))
    }

    /// Append lines to a session's log.
    pub fn append_lines(&self, id: u64, lines: &[LogLine]) -> Result<()> {
        if lines.is_empty() {
            return Ok(());
        }
        let path = self.log_path(id);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .with_context(|| format!("Failed to open {}", path.display()))?;
        write_lines(file, lines).with_context(|| format!("Failed to write {}", path.display()))
    }

    /// Replace a session's log with exactly these lines — the compaction step.
    pub fn rewrite_lines(&self, id: u64, lines: &[LogLine]) -> Result<()> {
        let path = self.log_path(id);
        // Write beside and rename over, so a crash mid-compaction leaves the
        // old log rather than half of the new one.
        let tmp = self.dir.join(format!("{id}.log.tmp"));
        let file = std::fs::File::create(&tmp)
            .with_context(|| format!("Failed to create {}", tmp.display()))?;
        write_lines(file, lines).with_context(|| format!("Failed to write {}", tmp.display()))?;
        std::fs::rename(&tmp, &path)
            .with_context(|| format!("Failed to replace {}", path.display()))
    }

    /// Forget a session.
    pub fn delete(&self, id: u64) {
        for path in [self.meta_path(id), self.log_path(id)] {
            if let Err(err) = std::fs::remove_file(&path)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(session = id, "couldn't delete {}: {err:#}", path.display());
            }
        }
    }

    /// Every stored session with its lines, oldest id first.
    ///
    /// Finished sessions created more than `ttl_hours` ago are deleted on the
    /// way past (zero keeps everything). A record that can't be read is
    /// dropped: it is from an older shape or a crash, and retrying it on every
    /// start would help nobody.
    pub fn load_all(&self, ttl_hours: u64) -> Vec<(StoredSession, Vec<LogLine>)> {
        let cutoff = (ttl_hours > 0)
            .then(|| chrono::Local::now() - chrono::Duration::hours(ttl_hours as i64));
        let mut out = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return out;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let Some(meta) = read_meta(&path) else {
                tracing::warn!(path = %path.display(), "dropping an unreadable watch session");
                let _ = std::fs::remove_file(&path);
                if let Some(stem) = path.file_stem() {
                    let _ = std::fs::remove_file(self.dir.join(stem).with_extension("log"));
                }
                continue;
            };
            let finished = !matches!(meta.status, RunStatus::Running);
            let expired = cutoff.is_some_and(|cutoff| {
                chrono::DateTime::parse_from_rfc3339(&meta.created_at)
                    .map(|at| at < cutoff)
                    .unwrap_or(false)
            });
            // A session still marked running was cut short by the restart;
            // its age is no reason to throw away the last thing it printed.
            if finished && expired {
                self.delete(meta.id);
                continue;
            }
            let lines = self.read_lines(meta.id);
            out.push((meta, lines));
        }
        out.sort_by_key(|(meta, _)| meta.id);
        out
    }

    /// A session's lines. A line that doesn't parse — the tail of a write the
    /// daemon died in the middle of — is skipped, not fatal.
    fn read_lines(&self, id: u64) -> Vec<LogLine> {
        let Ok(file) = std::fs::File::open(self.log_path(id)) else {
            return Vec::new();
        };
        std::io::BufReader::new(file)
            .lines()
            .map_while(|line| line.ok())
            .filter_map(|line| serde_json::from_str(&line).ok())
            .collect()
    }
}

fn write_lines(file: std::fs::File, lines: &[LogLine]) -> Result<()> {
    let mut out = std::io::BufWriter::new(file);
    for line in lines {
        serde_json::to_writer(&mut out, line)?;
        out.write_all(b"\n")?;
    }
    out.flush()?;
    Ok(())
}

fn read_meta(path: &Path) -> Option<StoredSession> {
    let text = std::fs::read_to_string(path).ok()?;
    let meta: StoredSession = serde_json::from_str(&text).ok()?;
    (meta.version == VERSION).then_some(meta)
}

/// The version stamp to write on a new record.
pub const fn version() -> u32 {
    VERSION
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch::Stream;

    fn store(name: &str) -> WatchStore {
        let dir = std::env::temp_dir().join(format!("ciab_watch_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        WatchStore::open_at(dir).expect("store opens")
    }

    fn meta(id: u64, created_at: &str, status: RunStatus) -> StoredSession {
        StoredSession {
            version: VERSION,
            id,
            project: "p".into(),
            command: "echo hi".into(),
            label: None,
            created_at: created_at.into(),
            started_at: created_at.into(),
            max_lines: 100,
            tags: vec!["nightly".into()],
            status,
            next_seq: 3,
        }
    }

    fn line(seq: u64, text: &str) -> LogLine {
        LogLine {
            seq,
            ts: "2026-12-08T00:00:00+00:00".into(),
            stream: Stream::Stdout,
            text: text.into(),
        }
    }

    #[test]
    fn a_session_and_its_lines_come_back() {
        let store = store("roundtrip");
        let now = chrono::Local::now().to_rfc3339();
        store
            .save_meta(&meta(4, &now, RunStatus::Exited(0)))
            .unwrap();
        store.append_lines(4, &[line(1, "one")]).unwrap();
        store.append_lines(4, &[line(2, "two")]).unwrap();

        let all = store.load_all(24);
        assert_eq!(all.len(), 1);
        let (meta, lines) = &all[0];
        assert_eq!(meta.id, 4);
        assert_eq!(meta.tags, vec!["nightly".to_string()]);
        let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["one", "two"]);

        store.rewrite_lines(4, &[line(2, "two")]).unwrap();
        assert_eq!(store.load_all(24)[0].1.len(), 1);

        store.delete(4);
        assert!(store.load_all(24).is_empty());
    }

    #[test]
    fn old_finished_sessions_expire_but_interrupted_ones_stay() {
        let store = store("ttl");
        let old = (chrono::Local::now() - chrono::Duration::hours(50)).to_rfc3339();
        store
            .save_meta(&meta(1, &old, RunStatus::Exited(0)))
            .unwrap();
        store.save_meta(&meta(2, &old, RunStatus::Running)).unwrap();

        let kept: Vec<u64> = store.load_all(24).iter().map(|(m, _)| m.id).collect();
        assert_eq!(kept, vec![2]);
        // Zero keeps everything.
        store
            .save_meta(&meta(3, &old, RunStatus::Exited(1)))
            .unwrap();
        assert_eq!(store.load_all(0).len(), 2);
    }

    #[test]
    fn a_torn_last_line_is_skipped() {
        let store = store("torn");
        let now = chrono::Local::now().to_rfc3339();
        store.save_meta(&meta(9, &now, RunStatus::Running)).unwrap();
        store.append_lines(9, &[line(1, "whole")]).unwrap();
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(store.log_path(9))
            .unwrap();
        f.write_all(b"{\"seq\":2,\"ts\":\"x").unwrap();

        let (_, lines) = &store.load_all(0)[0];
        assert_eq!(lines.len(), 1);
    }
}

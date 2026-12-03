//! `--respawn`: keep a run alive, and restart the part of it whose files moved.
//!
//! A step's `cache.inputs` already say exactly which files it reads — that is
//! what its cache key is made of. With `--respawn`, the run watches those same
//! files. When one changes:
//!
//! * a step that is **running** is stopped and started again, so it never
//!   finishes on sources that are already out of date;
//! * a step that has **finished** — run, served from the cache, failed — is
//!   put back to pending, and so is everything downstream of it, which then
//!   reruns in order exactly as it did the first time;
//! * a **background** task is restarted in place, so a dev server picks up
//!   the change without the rest of the graph being disturbed;
//! * a step that hasn't **started** yet needs nothing: it will read the new
//!   files when it gets there.
//!
//! Once the graph has settled the run stays up, watching, until it is
//! stopped (Ctrl-C, or Stop on the run page). Steps with no cache inputs are
//! never restarted on their own account — there's nothing to say what they
//! read — but they still rerun when something upstream of them does.
//!
//! Watching is a poll of file metadata, not of contents: every
//! [`TICK`] the known input files are `stat`ed, and every [`RELIST`] the input
//! globs are expanded again to notice files that appeared or vanished. A
//! change is acted on only once it has held still for one tick, so an editor
//! writing a file in several pieces — or `git checkout` rewriting dozens —
//! restarts each affected step once rather than once per write.
//!
//! Files any step in the graph declares as `cache.outputs` are never watched.
//! A step's own outputs landing in its inputs would otherwise restart it
//! forever, and an upstream step's outputs changing already reruns its
//! dependents through the graph's own edges.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::cache::CacheConfig;
use crate::cache::graph::StepContext;
use crate::run::RunStep;

/// How often the known input files are checked.
pub const TICK: Duration = Duration::from_millis(500);
/// How often the input globs are expanded afresh, to see files that were
/// created or deleted since.
pub const RELIST: Duration = Duration::from_secs(4);

/// A file's metadata as last seen: modification time and length. A file that
/// has gone is `None`.
type Stamp = Option<(SystemTime, u64)>;

/// One watched step.
struct Watched {
    /// Its resolved cache settings, for expanding `inputs` again.
    config: CacheConfig,
    /// Its own sub-workspace, relative to the root (see
    /// [`CacheConfig::list_inputs`]).
    own: Option<String>,
    /// What its inputs looked like when it last started.
    baseline: BTreeMap<String, Stamp>,
    /// A change seen on the last tick, waiting to be seen again unchanged
    /// before it's acted on.
    settling: Option<BTreeMap<String, Stamp>>,
}

/// A step whose inputs changed, and the first file that did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub step: String,
    pub file: String,
    /// How many files changed in all.
    pub count: usize,
}

impl Change {
    /// "src/main.rs changed" / "src/main.rs and 3 more changed".
    pub fn describe(&self) -> String {
        match self.count {
            0 | 1 => format!("{} changed", self.file),
            n => format!("{} and {} more changed", self.file, n - 1),
        }
    }
}

/// The run's file watcher.
pub struct Respawn {
    dir: PathBuf,
    watched: BTreeMap<String, Watched>,
    /// Every file any step in the graph declares as an output.
    outputs: HashSet<String>,
    /// Output patterns, kept to refresh [`Self::outputs`].
    output_configs: Vec<CacheConfig>,
    last_list: Instant,
    /// Files per step as of the last listing.
    files: BTreeMap<String, Vec<String>>,
    interval: tokio::time::Interval,
}

impl Respawn {
    /// Watch the inputs of every step in `steps` that declares some.
    ///
    /// Resolved through the same context the cache uses, so "this step's
    /// inputs" means one thing whether the cache is deciding about it or
    /// `--respawn` is watching it.
    pub fn plan(dir: &Path, steps: &[RunStep], context: &dyn StepContext) -> Self {
        let mut watched = BTreeMap::new();
        let mut output_configs = Vec::new();
        for step in steps.iter().filter(|s| !s.recover) {
            if step.is_prefetch() || step.is_assume_role() {
                continue;
            }
            let config = context.cache_config(step);
            if !config.outputs.is_empty() {
                output_configs.push(config.clone());
            }
            if config.why_disabled().is_some()
                || (config.inputs.is_empty() && config.upstream_outputs.is_empty())
            {
                continue;
            }
            watched.insert(
                step.name.clone(),
                Watched {
                    config,
                    own: context.member(step),
                    baseline: BTreeMap::new(),
                    settling: None,
                },
            );
        }

        let mut interval = tokio::time::interval(TICK);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut respawn = Respawn {
            dir: dir.to_path_buf(),
            watched,
            outputs: HashSet::new(),
            output_configs,
            last_list: Instant::now(),
            files: BTreeMap::new(),
            interval,
        };
        respawn.relist();
        let names: Vec<String> = respawn.watched.keys().cloned().collect();
        for name in names {
            respawn.rebaseline(&name);
        }
        respawn
    }

    /// How many steps are being watched.
    pub fn len(&self) -> usize {
        self.watched.len()
    }

    /// Whether no step declared anything to watch.
    pub fn is_empty(&self) -> bool {
        self.watched.is_empty()
    }

    /// Take `step`'s inputs as they are now as the ones it started with.
    ///
    /// Called as a step (re)starts: whatever it reads from here on is what it
    /// was run against, and only a change after this point is news.
    pub fn rebaseline(&mut self, step: &str) {
        let stamps = self.stamps(step);
        if let Some(watched) = self.watched.get_mut(step) {
            watched.baseline = stamps;
            watched.settling = None;
        }
    }

    /// Wait for the next tick and report the watched steps whose inputs have
    /// changed and settled. `quiet` steps — ones that haven't started — are
    /// re-baselined instead of reported: they'll read the new files anyway.
    ///
    /// Cancel-safe: the only await is the interval's tick, and all the state
    /// lives in `self`, so losing a `select!` race loses nothing.
    pub async fn changes(&mut self, quiet: impl Fn(&str) -> bool) -> Vec<Change> {
        loop {
            self.interval.tick().await;
            let found = blocking(|| self.scan(&quiet));
            if !found.is_empty() {
                return found;
            }
        }
    }

    /// One look at the files.
    fn scan(&mut self, quiet: &dyn Fn(&str) -> bool) -> Vec<Change> {
        if self.last_list.elapsed() >= RELIST {
            self.relist();
        }
        let names: Vec<String> = self.watched.keys().cloned().collect();
        let mut found = Vec::new();
        for name in names {
            let now = self.stamps(&name);
            let Some(watched) = self.watched.get_mut(&name) else {
                continue;
            };
            if quiet(&name) {
                watched.baseline = now;
                watched.settling = None;
                continue;
            }
            if now == watched.baseline {
                watched.settling = None;
                continue;
            }
            // Seen once: wait a tick to see that it has stopped moving.
            if watched.settling.as_ref() != Some(&now) {
                watched.settling = Some(now);
                continue;
            }
            let changed = differences(&watched.baseline, &now);
            watched.baseline = now;
            watched.settling = None;
            if let Some(first) = changed.first() {
                found.push(Change {
                    step: name.clone(),
                    file: first.clone(),
                    count: changed.len(),
                });
            }
        }
        found
    }

    /// Expand every watched step's input globs again.
    fn relist(&mut self) {
        let dir = self.dir.clone();
        let mut memo = crate::cache::scope::Remembered::default();
        memo.run(|| {
            let mut outputs = HashSet::new();
            for config in &self.output_configs {
                if let Ok(files) = config.list_outputs(&dir) {
                    outputs.extend(files.into_iter().map(|f| f.path));
                }
            }
            self.outputs = outputs;
            for (name, watched) in &self.watched {
                let listed = match watched.config.list_inputs(&dir, watched.own.as_deref()) {
                    Ok(files) => files
                        .into_iter()
                        .map(|f| f.path)
                        .filter(|p| !self.outputs.contains(p))
                        .collect(),
                    // A glob that can't be expanded right now (a directory
                    // mid-rename) keeps the last good listing.
                    Err(_) => continue,
                };
                self.files.insert(name.clone(), listed);
            }
        });
        self.last_list = Instant::now();
    }

    /// `stat` every file `step` was last listed as reading.
    fn stamps(&self, step: &str) -> BTreeMap<String, Stamp> {
        let Some(files) = self.files.get(step) else {
            return BTreeMap::new();
        };
        files
            .iter()
            .map(|path| {
                let stamp = std::fs::metadata(self.dir.join(path))
                    .ok()
                    .map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()));
                (path.clone(), stamp)
            })
            .collect()
    }
}

/// The paths that differ between two looks — changed, created or deleted —
/// in path order.
fn differences(before: &BTreeMap<String, Stamp>, after: &BTreeMap<String, Stamp>) -> Vec<String> {
    let keys: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    keys.into_iter()
        .filter(|k| before.get(*k) != after.get(*k))
        .cloned()
        .collect()
}

/// Every step downstream of `from`, through `needs`, `from` included.
pub fn downstream<'a>(steps: &'a [RunStep], from: &str) -> Vec<&'a str> {
    let mut dependents: HashMap<&str, Vec<&str>> = HashMap::new();
    for step in steps {
        for need in &step.needs {
            dependents
                .entry(need.as_str())
                .or_default()
                .push(step.name.as_str());
        }
    }
    let Some(start) = steps.iter().find(|s| s.name == from) else {
        return Vec::new();
    };
    let mut seen: Vec<&str> = vec![start.name.as_str()];
    let mut queue = vec![start.name.as_str()];
    while let Some(at) = queue.pop() {
        for next in dependents.get(at).into_iter().flatten() {
            if !seen.contains(next) {
                seen.push(next);
                queue.push(next);
            }
        }
    }
    seen
}

/// Disk-bound work off the runtime's worker, where the runtime allows it.
fn blocking<T>(work: impl FnOnce() -> T) -> T {
    use tokio::runtime::{Handle, RuntimeFlavor};
    match Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(work)
        }
        _ => work(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(name: &str, needs: &[&str]) -> RunStep {
        RunStep {
            name: name.into(),
            needs: needs.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn downstream_follows_needs_transitively() {
        let steps = vec![
            step("a", &[]),
            step("b", &["a"]),
            step("c", &["b"]),
            step("d", &[]),
        ];
        let mut got = downstream(&steps, "a");
        got.sort();
        assert_eq!(got, ["a", "b", "c"]);
        assert_eq!(downstream(&steps, "d"), ["d"]);
        assert!(downstream(&steps, "missing").is_empty());
    }

    #[test]
    fn a_change_is_described_by_its_first_file() {
        let one = Change {
            step: "s".into(),
            file: "src/a.rs".into(),
            count: 1,
        };
        assert_eq!(one.describe(), "src/a.rs changed");
        let many = Change { count: 4, ..one };
        assert_eq!(many.describe(), "src/a.rs and 3 more changed");
    }

    #[test]
    fn differences_include_created_and_deleted_files() {
        let t = SystemTime::UNIX_EPOCH;
        let before: BTreeMap<String, Stamp> = [
            ("a".to_string(), Some((t, 1))),
            ("b".to_string(), Some((t, 1))),
        ]
        .into();
        let after: BTreeMap<String, Stamp> = [
            ("a".to_string(), Some((t, 2))),
            ("b".to_string(), Some((t, 1))),
            ("c".to_string(), Some((t, 1))),
        ]
        .into();
        assert_eq!(differences(&before, &after), ["a", "c"]);
    }
}

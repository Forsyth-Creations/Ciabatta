//! `--diagnostics`: where a run's own time went.
//!
//! A run already says how long each step took. This is for the rest — the time
//! between the command and the first step, and a run that takes ten seconds to
//! find it has nothing to do. The code marks what it is doing with [`phase`],
//! [`detail`] and [`step`], and once the run is over [`report`] adds it up.
//!
//! One recorder for the process, because a terminal run is a process. Nothing
//! is recorded until [`enable`]d; until then a mark costs one atomic read.

use std::borrow::Cow;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How many of the slowest steps to decide about are named.
const SLOWEST: usize = 5;

static ENABLED: AtomicBool = AtomicBool::new(false);
static RECORDED: Mutex<Option<Recorded>> = Mutex::new(None);

struct Recorded {
    since: Instant,
    /// What the run did, one thing after another, so these add up to it.
    phases: Vec<Entry>,
    /// Work inside the phases, wherever it was asked for. These overlap.
    details: Vec<Entry>,
    /// Deciding about each step.
    steps: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    name: Cow<'static, str>,
    took: Duration,
    times: usize,
}

#[derive(Clone, Copy)]
enum Kind {
    Phase,
    Detail,
    Step,
}

/// Start recording. The run is timed from here.
pub fn enable() {
    *RECORDED.lock().unwrap() = Some(Recorded {
        since: Instant::now(),
        phases: Vec::new(),
        details: Vec::new(),
        steps: Vec::new(),
    });
    ENABLED.store(true, Ordering::Relaxed);
}

/// Time a part of the run, until the returned value is dropped. Phases follow
/// one another: one inside another would be counted twice.
#[must_use]
pub fn phase(name: &'static str) -> Timing {
    Timing::start(Kind::Phase, || name.into())
}

/// Time work done as part of a phase, such as hashing files.
#[must_use]
pub fn detail(name: &'static str) -> Timing {
    Timing::start(Kind::Detail, || name.into())
}

/// Time deciding about the step `name`.
#[must_use]
pub fn step(name: &str) -> Timing {
    Timing::start(Kind::Step, || name.to_string().into())
}

/// Something being timed. Dropping it records how long it took.
pub struct Timing(Option<(Kind, Cow<'static, str>, Instant)>);

impl Timing {
    fn start(kind: Kind, name: impl FnOnce() -> Cow<'static, str>) -> Self {
        Timing(
            ENABLED
                .load(Ordering::Relaxed)
                .then(|| (kind, name(), Instant::now())),
        )
    }
}

impl Drop for Timing {
    fn drop(&mut self) {
        let Some((kind, name, started)) = self.0.take() else {
            return;
        };
        let took = started.elapsed();
        if let Ok(mut recorded) = RECORDED.lock()
            && let Some(recorded) = recorded.as_mut()
        {
            let entries = match kind {
                Kind::Phase => &mut recorded.phases,
                Kind::Detail => &mut recorded.details,
                Kind::Step => &mut recorded.steps,
            };
            add(entries, name, took);
        }
    }
}

fn add(entries: &mut Vec<Entry>, name: Cow<'static, str>, took: Duration) {
    match entries.iter_mut().find(|e| e.name == name) {
        Some(entry) => {
            entry.took += took;
            entry.times += 1;
        }
        None => entries.push(Entry {
            name,
            took,
            times: 1,
        }),
    }
}

/// Stop recording and lay out what was recorded. `None` if nothing was.
pub fn report() -> Option<String> {
    ENABLED.store(false, Ordering::Relaxed);
    let recorded = RECORDED.lock().ok()?.take()?;
    let total = recorded.since.elapsed();
    Some(render(
        total,
        &recorded.phases,
        recorded.details,
        recorded.steps,
    ))
}

fn render(
    total: Duration,
    phases: &[Entry],
    mut details: Vec<Entry>,
    mut steps: Vec<Entry>,
) -> String {
    let mut out = format!("\nDiagnostics: {} in all\n", millis(total));
    let mut section = |title: &str, entries: &[Entry]| {
        if entries.is_empty() {
            return;
        }
        out.push_str(&format!("\n  {title}\n"));
        for entry in entries {
            let share = 100.0 * entry.took.as_secs_f64() / total.as_secs_f64().max(f64::EPSILON);
            let times = match entry.times {
                0 | 1 => String::new(),
                n => format!(" ({n} times)"),
            };
            out.push_str(&format!(
                "    {:>9}  {share:>3.0}%  {}{times}\n",
                millis(entry.took),
                entry.name,
            ));
        }
    };

    let mut phases = phases.to_vec();
    let accounted: Duration = phases.iter().map(|p| p.took).sum();
    phases.push(Entry {
        name: "everything else".into(),
        took: total.saturating_sub(accounted),
        times: 1,
    });
    section("In order", &phases);
    details.sort_by_key(|d| std::cmp::Reverse(d.took));
    section("Spent within those on (these overlap)", &details);
    steps.sort_by_key(|s| std::cmp::Reverse(s.took));
    steps.truncate(SLOWEST);
    section("Slowest steps to decide about", &steps);
    out
}

fn millis(d: Duration) -> String {
    match d.as_millis() {
        ms if ms < 10_000 => format!("{ms}ms"),
        _ => crate::run::engine::format_duration(d),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &'static str, ms: u64, times: usize) -> Entry {
        Entry {
            name: name.into(),
            took: Duration::from_millis(ms),
            times,
        }
    }

    #[test]
    fn the_same_name_adds_up() {
        let mut entries = Vec::new();
        for ms in [5, 7] {
            add(&mut entries, "hash".into(), Duration::from_millis(ms));
        }
        add(&mut entries, "walk".into(), Duration::from_millis(1));
        assert_eq!(entries, [entry("hash", 12, 2), entry("walk", 1, 1)]);
    }

    #[test]
    fn a_report_accounts_for_the_whole_run() {
        let steps = (0..9).map(|n| entry("s", n, 1)).collect();
        let text = render(
            Duration::from_millis(1000),
            &[entry("compile", 200, 1), entry("decide", 700, 40)],
            vec![entry("walk", 10, 1), entry("hash", 600, 40)],
            steps,
        );
        assert!(text.contains("700ms   70%  decide (40 times)"), "{text}");
        assert!(text.contains("100ms   10%  everything else"), "{text}");
        assert!(
            text.find("hash").unwrap() < text.find("walk").unwrap(),
            "what cost most comes first: {text}"
        );
        assert_eq!(text.matches("  s\n").count(), SLOWEST, "{text}");
    }
}

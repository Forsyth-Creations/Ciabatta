//! Which steps a run did the work of because the cache couldn't answer for
//! them — what the terminal says once the run is over.
//!
//! Collected from the same updates every view is made of, so the plain
//! terminal and the TUI can't disagree about it.

use owo_colors::{OwoColorize, Style};

use crate::cache::Reason;
use crate::runner::ProgressUpdate;

/// One step the cache looked at.
#[derive(Debug)]
struct Seen {
    step: String,
    /// Why it had to run, or `None` when the cache answered.
    miss: Option<String>,
    started: bool,
    failed: bool,
}

/// What the cache made of a run's steps so far, in the order it was asked.
#[derive(Debug, Default)]
pub struct Reran {
    seen: Vec<Seen>,
    /// A step was looked up. Without one the project isn't caching anything,
    /// and "not from the cache" would be every step of every run.
    in_play: bool,
}

impl Reran {
    pub fn observe(&mut self, update: &ProgressUpdate) {
        match update {
            ProgressUpdate::StepCache { step, report, .. } => {
                let miss = match report.outcome.as_str() {
                    "fresh" | "hit" => None,
                    "uncached" => Some(format!("not cached: {}", report.summary)),
                    _ => Some(
                        report
                            .reason
                            .as_ref()
                            .map_or_else(|| report.summary.clone(), Reason::describe),
                    ),
                };
                self.in_play |= report.outcome != "uncached";
                match self.find(step) {
                    // Sent again once a step's result is stored, and when a
                    // respawned step is looked up afresh.
                    Some(seen) => seen.miss = miss,
                    None => self.seen.push(Seen {
                        step: step.clone(),
                        miss,
                        started: false,
                        failed: false,
                    }),
                }
            }
            ProgressUpdate::StepStarted { step, .. } => {
                if let Some(seen) = self.find(step) {
                    seen.started = true;
                    seen.failed = false;
                }
            }
            ProgressUpdate::StepFinished { step, ok, .. } => {
                if let Some(seen) = self.find(step) {
                    seen.failed = !ok;
                }
            }
            _ => {}
        }
    }

    fn find(&mut self, step: &str) -> Option<&mut Seen> {
        self.seen.iter_mut().find(|s| s.step == step)
    }

    /// The steps that ran on a miss, a line each under a heading — or `None`
    /// when there is nothing to say: no step was looked up in the cache.
    pub fn render(&self, coloured: bool) -> Option<String> {
        if !self.in_play {
            return None;
        }
        let good = crate::color::paint(coloured, Style::new().green());
        let ran: Vec<(&Seen, &String)> = self
            .seen
            .iter()
            .filter(|s| s.started)
            .filter_map(|s| Some((s, s.miss.as_ref()?)))
            .collect();
        if ran.is_empty() {
            return Some(
                "✓ Nothing was re-run: the cache had every step"
                    .style(good)
                    .to_string(),
            );
        }
        let mut lines = vec![format!(
            "↻ Re-run, not from the cache: {} step{}",
            ran.len(),
            if ran.len() == 1 { "" } else { "s" }
        )];
        lines.extend(ran.iter().map(|(seen, why)| {
            let failed = if seen.failed { " (failed)" } else { "" };
            format!("    {}{failed} — {why}", seen.step)
        }));
        // Styled a line at a time, so no escape spans a line break.
        let lines: Vec<String> = lines.iter().map(|l| l.style(good).to_string()).collect();
        Some(lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::cached::CacheReport;

    fn cache(step: &str, outcome: &str, reason: Option<Reason>) -> ProgressUpdate {
        ProgressUpdate::StepCache {
            workflow: "w".into(),
            step: step.into(),
            report: Box::new(CacheReport {
                outcome: outcome.into(),
                summary: "caching is off".into(),
                reason,
                ..Default::default()
            }),
        }
    }

    fn started(step: &str) -> ProgressUpdate {
        ProgressUpdate::StepStarted {
            workflow: "w".into(),
            step: step.into(),
        }
    }

    fn after(updates: &[ProgressUpdate]) -> Option<String> {
        let mut reran = Reran::default();
        updates.iter().for_each(|u| reran.observe(u));
        reran.render(false)
    }

    #[test]
    fn it_names_each_step_the_cache_could_not_answer_for() {
        let changed = Reason::InputsChanged {
            changed: vec!["src/a.rs".into()],
            total: 1,
        };
        let why = changed.describe();
        let text = after(&[
            cache("lint", "fresh", None),
            cache("api:build", "rebuild", Some(changed)),
            started("api:build"),
            cache("deploy", "uncached", None),
            started("deploy"),
            ProgressUpdate::StepFinished {
                workflow: "w".into(),
                step: "deploy".into(),
                ok: false,
            },
            // Decided, but the run stopped before it started.
            cache("ui:build", "rebuild", Some(Reason::NeverBuilt)),
        ])
        .unwrap();
        assert_eq!(
            text,
            format!(
                "↻ Re-run, not from the cache: 2 steps\n    api:build — {why}\n    \
                 deploy (failed) — not cached: caching is off"
            )
        );
    }

    #[test]
    fn a_run_the_cache_answered_or_had_no_part_in() {
        assert!(
            after(&[cache("a", "hit", None)])
                .unwrap()
                .contains("Nothing was re-run")
        );
        // No caching in this project: nothing to report on.
        assert_eq!(after(&[cache("a", "uncached", None), started("a")]), None);
        assert_eq!(after(&[started("a")]), None);
    }

    #[test]
    fn it_is_green_a_line_at_a_time() {
        let mut reran = Reran::default();
        reran.observe(&cache("a", "rebuild", Some(Reason::NeverBuilt)));
        reran.observe(&started("a"));
        let text = reran.render(true).unwrap();
        assert!(
            text.lines().all(|l| l.starts_with("\u{1b}[32m")),
            "{text:?}"
        );
    }
}

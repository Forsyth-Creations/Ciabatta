//! What a target depends on, in one place.
//!
//! A ciabatta target — one node of a run graph — is defined by five things, and
//! until now each of them lived somewhere different: the files it reads and
//! writes in its `cache:` section, the variables it needs half in that section
//! and half in the commands themselves, the commands in `run`/`script`/`workflow`,
//! and the targets it needs in `needs`. Anyone asking "why did this rebuild?" or
//! "what does this actually touch?" had to assemble that answer by hand.
//!
//! This module assembles it once, from the same resolution the cache itself
//! uses, and hands the result to the three places that should have had it all
//! along: the summary `ciabatta run` prints before it starts, the web viewer's
//! step panel, and `ciabatta dry-run`'s explanation of a miss.
//!
//! Listing is deliberately cheap — no file is read, only found (see
//! [`crate::cache::list_matching`]) — because a summary printed before every
//! run must not cost what the run costs.

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cache::cli::WorkspaceContext;
use crate::cache::graph::StepContext;
use crate::config::CiabattaConfig;
use crate::run::RunStep;
use crate::workspace::Workspace;

/// Everything one target depends on, and everything it produces.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TargetDeps {
    /// The target's name in the graph.
    pub name: String,
    /// The sub-workspace it came from, when the run is a monorepo graph.
    pub workspace: Option<String>,
    /// Where its `inputs` and `outputs` are resolved from, relative to the
    /// project root (`.` for the root itself).
    pub dir: String,

    /// The commands it runs to produce its outputs, as they go into its cache
    /// key — an inline `run`, a `script:<path>`, or a `workflow:<name>`.
    pub commands: Vec<String>,

    /// The input globs it declares (its own, or the ones it inherited).
    pub inputs: Vec<String>,
    /// The output globs it declares.
    pub outputs: Vec<String>,
    /// Globs excluded from its inputs, including the sub-workspaces excluded
    /// automatically.
    pub exclude: Vec<String>,
    /// `inputs` and `outputs` as its config writes them, without what
    /// `cache.cargo` resolved — what the web app's file picker starts from and
    /// saves back, so a Cargo closure is never frozen into a hand-written list.
    #[serde(default)]
    pub declared_inputs: Vec<String>,
    #[serde(default)]
    pub declared_outputs: Vec<String>,
    /// The earlier steps whose outputs it reads (`cache.inputs_from`), as
    /// written; their output patterns are already among `inputs`.
    #[serde(default)]
    pub declared_inputs_from: Vec<String>,

    /// The input files those globs currently match.
    pub input_files: usize,
    /// Their total size in bytes.
    pub input_bytes: u64,
    /// The output files currently on disk.
    pub output_files: usize,
    pub output_bytes: u64,

    /// The input files themselves, when the caller asked for [`Detail::Files`].
    ///
    /// Empty by default, and skipped when serialized, because the callers that
    /// want a *count* are the frequent ones — a run summary and a live web view,
    /// once per step per run — and a monorepo's input set is thousands of paths
    /// that would be carried through both for nothing. `ciabatta why --all` is
    /// the caller that wants them, once, because somebody asked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub input_list: Vec<crate::cache::FileHash>,
    /// The output files themselves, on the same terms.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub output_list: Vec<crate::cache::FileHash>,

    /// The environment variables it declares as dependencies — the ones folded
    /// into its cache key.
    pub env: Vec<String>,
    /// Variables it *reads* without declaring: `$VAR` in its command, its
    /// working directory, or its conditions. Not part of the key, which is
    /// exactly why they're worth showing — an undeclared variable that changes
    /// the build is how a cache serves the wrong answer.
    pub env_refs: Vec<String>,

    /// The other targets it depends on.
    pub needs: Vec<String>,

    /// What `cache.cargo` resolved to: one line per package in the closure,
    /// saying where it lives and why it's there. Its paths are already folded
    /// into `inputs`, `outputs` and `exclude`; this is the explanation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cargo: Vec<String>,
    /// Why `cache.cargo` couldn't be resolved, when it couldn't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cargo_error: Option<String>,
    /// Files rustc reports the last build reading that no input covers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undeclared_reads: Vec<String>,
    /// Variables its build scripts asked to be rerun on that don't key it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undeclared_build_env: Vec<String>,
    /// Files its inputs match that an output pattern also covers: treated as
    /// outputs only, and worth a warning.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs_in_inputs: Vec<String>,
    /// Paths its inputs match that a policy leaves out — `.gitignore`,
    /// `exclude`, an output pattern, another sub-workspace — each with the
    /// rule responsible. See [`crate::cache::CacheConfig::excluded_inputs`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_inputs: Vec<crate::cache::ExcludedInput>,
    /// Input globs that match no file, each with what is probably wrong.
    ///
    /// "0 files" next to a list of globs that plainly name files reads as the
    /// cache being broken. Usually it is the path: every `cache:` path is
    /// relative to the workspace root, so a package's `src/**` has to be
    /// written `packages/api/src/**` — and a glob written relative to the
    /// package matches nothing at the root.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmatched_inputs: Vec<UnmatchedGlob>,

    /// Whether the cache is in play for it.
    pub cached: bool,
    /// Why it isn't, when it isn't.
    pub why_uncached: Option<String>,
}

/// A declared input glob that matches nothing, and the likely reason.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UnmatchedGlob {
    pub glob: String,
    /// What it would have to say to match, when that can be worked out — the
    /// same glob under the step's own sub-workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
    /// One sentence on why it matches nothing.
    pub reason: String,
}

/// Why each of `globs` matches no file under `dir`, for those that don't.
///
/// Each is tried on its own, against the files as they are, without the
/// exclusions — then, if that finds nothing, under the step's sub-workspace.
/// Best-effort: a glob that can't be listed is skipped rather than reported.
pub fn unmatched_inputs(
    cache: &crate::cache::CacheConfig,
    dir: &Path,
    member: Option<&str>,
    excluded: &[crate::cache::ExcludedInput],
) -> Vec<UnmatchedGlob> {
    let listed = |glob: &str| crate::cache::list_matching(dir, &[glob.to_string()], &[]).ok();
    // What the inputs keep once exclusions and .gitignore have had their say.
    let kept: Option<std::collections::HashSet<String>> = cache
        .list_inputs(dir, member)
        .ok()
        .map(|files| files.into_iter().map(|f| f.path).collect());
    let mut unmatched = Vec::new();
    for glob in &cache.inputs {
        // Nearly every glob is fine, and this answers that without listing the
        // `node_modules/` beside what it matches.
        if cache.contributes(glob, dir, member) {
            continue;
        }
        let Some(alone) = listed(glob) else { continue };
        if !alone.is_empty() {
            // It matches files. Worth saying only when every one of them is
            // then left out, so that it contributes nothing at all.
            let contributes = kept
                .as_ref()
                .is_none_or(|kept| alone.iter().any(|f| kept.contains(&f.path)));
            if !contributes {
                // Name the rules that took them, rather than listing every
                // rule there is.
                let took: Vec<crate::cache::ExcludedInput> = excluded
                    .iter()
                    .filter(|e| {
                        alone.iter().any(|f| {
                            f.path == e.path
                                || (e.dir && f.path.starts_with(&format!("{}/", e.path)))
                        })
                    })
                    .cloned()
                    .collect();
                unmatched.push(UnmatchedGlob {
                    glob: glob.clone(),
                    suggestion: None,
                    reason: if took.is_empty() {
                        format!(
                            "matches {} file(s), but every one is left out — by `exclude`, by \
                             an output pattern, or by .gitignore",
                            alone.len()
                        )
                    } else {
                        format!(
                            "matches {} file(s), but every one is left out: {}",
                            alone.len(),
                            crate::cache::describe_excluded(&took)
                        )
                    },
                });
            }
            continue;
        }
        let prefixed = member
            .map(|rel| format!("{rel}/{}", glob.trim_start_matches("./")))
            .filter(|candidate| listed(candidate).is_some_and(|files| !files.is_empty()));
        unmatched.push(match prefixed {
            Some(suggestion) => UnmatchedGlob {
                reason: format!(
                    "matches nothing at the workspace root, which every cache path is relative \
                     to — written from the sub-workspace, it is `{suggestion}`"
                ),
                glob: glob.clone(),
                suggestion: Some(suggestion),
            },
            None => UnmatchedGlob {
                glob: glob.clone(),
                suggestion: None,
                reason: "matches no file — paths are relative to the workspace root".to_string(),
            },
        });
    }
    unmatched
}

impl TargetDeps {
    /// The variables it reads but never declared, so a change to one of them
    /// would not invalidate its cache entry.
    pub fn undeclared_env(&self) -> Vec<&str> {
        self.env_refs
            .iter()
            .filter(|key| !self.env.contains(*key))
            .map(String::as_str)
            .collect()
    }
}

/// How much of the file sets to carry back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    /// How many files there are and how big they are, and nothing more.
    Counts,
    /// Every matched path as well, in `input_list` / `output_list`.
    Files,
}

/// Assemble the dependency view for every step in a resolved graph.
///
/// `steps` are the run's steps in graph order. Recovery nodes are left out:
/// they aren't part of the success graph and produce nothing.
pub fn collect(config: &CiabattaConfig, root: &Path, steps: &[RunStep]) -> Vec<TargetDeps> {
    collect_with(config, root, steps, Detail::Counts)
}

/// [`collect`], keeping the matched paths as well as counting them.
pub fn collect_with(
    config: &CiabattaConfig,
    root: &Path,
    steps: &[RunStep],
    detail: Detail,
) -> Vec<TargetDeps> {
    crate::cache::scope::planning(|| collect_now(config, root, steps, detail))
}

fn collect_now(
    config: &CiabattaConfig,
    root: &Path,
    steps: &[RunStep],
    detail: Detail,
) -> Vec<TargetDeps> {
    // A run started inside one package still needs its siblings' settings, since
    // a compiled workflow graph spans them. No workspace is an ordinary state:
    // then every step resolves against the root project's own config.
    let workspace = Workspace::discover(root).ok();
    let context = WorkspaceContext {
        workspace: workspace.as_ref(),
        root: root.to_path_buf(),
        config,
    };

    // Each step's account is its own, so they are worked out side by side. A
    // thread remembers what it learned for its own steps only, which is why
    // there are few of them.
    let counted: Vec<&RunStep> = steps.iter().filter(|step| !step.recover).collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let chunks = counted.chunks(counted.len().div_ceil(threads).max(1));
    let mut all: Vec<TargetDeps> = std::thread::scope(|scope| {
        let running: Vec<_> = chunks
            .map(|chunk| {
                let context = &context;
                scope.spawn(move || {
                    crate::cache::scope::planning(|| {
                        chunk
                            .iter()
                            .map(|step| one(context, root, step, detail))
                            .collect::<Vec<_>>()
                    })
                })
            })
            .collect();
        running
            .into_iter()
            .flat_map(|thread| match thread.join() {
                Ok(deps) => deps,
                Err(panic) => std::panic::resume_unwind(panic),
            })
            .collect()
    });

    // A file rustc read that an upstream step produced is keyed through
    // `needs` already — only what nobody accounts for is worth a warning.
    if all.iter().any(|d| !d.undeclared_reads.is_empty()) {
        let mut produced = crate::cache::Produced::default();
        for step in steps.iter().filter(|s| !s.recover) {
            let cache = context.cache_config(step);
            let outputs = cache.list_outputs(&context.dir(step)).unwrap_or_default();
            produced.record(&step.name, &step.needs, &outputs);
        }
        for deps in &mut all {
            let upstream = produced.upstream_of(&deps.needs);
            deps.undeclared_reads.retain(|r| !upstream.contains(r));
        }
    }
    all
}

fn one(context: &WorkspaceContext<'_>, root: &Path, step: &RunStep, detail: Detail) -> TargetDeps {
    let cache = context.cache_config(step);
    let dir = context.dir(step);
    let member = context.member(step);

    // Best-effort: a directory that can't be walked costs a count in a summary,
    // not the run itself.
    let inputs = cache
        .list_inputs(&dir, member.as_deref())
        .unwrap_or_default();
    let outputs = cache.list_outputs(&dir).unwrap_or_default();
    let excluded_inputs = cache
        .excluded_inputs(&dir, member.as_deref())
        .unwrap_or_default();
    // On, with inputs declared, but they resolve to no file: not cached, the
    // same as `plan` decides — see `crate::cache::describe_no_inputs`.
    let no_inputs = (cache.why_disabled().is_none() && inputs.is_empty())
        .then(|| crate::cache::describe_no_inputs(&excluded_inputs));

    let mut exclude = cache.input_exclude(&dir, member.as_deref());
    let mut inputs_declared = cache.inputs.clone();
    inputs_declared.extend(cache.upstream_outputs.iter().cloned());
    let mut outputs_declared = cache.outputs.clone();
    let mut cargo = Vec::new();
    let mut cargo_error = None;
    match cache.cargo_resolved(&dir) {
        Ok(Some(resolved)) => {
            inputs_declared.extend(resolved.inputs.iter().cloned());
            outputs_declared.extend(resolved.outputs.iter().cloned());
            exclude.extend(resolved.exclude.iter().cloned());
            // A sibling the closure reaches into is not excluded after all.
            exclude.retain(|e| !resolved.reaches_into(e) || cache.exclude.contains(e));
            cargo = resolved
                .packages
                .iter()
                .map(|p| describe_package(&dir, member.as_deref(), p))
                .collect();
        }
        Ok(None) => {}
        Err(error) => cargo_error = Some(format!("{error:#}")),
    }
    exclude.sort();
    exclude.dedup();
    // A path both written by hand and resolved by Cargo is one input, once.
    let mut seen = std::collections::HashSet::new();
    inputs_declared.retain(|p| seen.insert(p.clone()));
    let mut seen = std::collections::HashSet::new();
    outputs_declared.retain(|p| seen.insert(p.clone()));

    TargetDeps {
        name: step.name.clone(),
        workspace: step.workspace.clone(),
        dir: relative(root, &dir),
        commands: crate::cache::graph::commands_of(step),
        declared_inputs: cache.inputs.clone(),
        declared_outputs: cache.outputs.clone(),
        declared_inputs_from: cache.inputs_from.clone(),
        inputs: inputs_declared,
        outputs: outputs_declared,
        exclude,
        input_files: inputs.len(),
        input_bytes: inputs.iter().map(|f| f.size).sum::<u64>(),
        output_files: outputs.len(),
        output_bytes: outputs.iter().map(|f| f.size).sum(),
        input_list: match detail {
            Detail::Files => inputs,
            Detail::Counts => Vec::new(),
        },
        output_list: match detail {
            Detail::Files => outputs,
            Detail::Counts => Vec::new(),
        },
        env: cache.env.clone(),
        env_refs: super::envdeps::step_refs(step),
        needs: step.needs.clone(),
        cargo,
        undeclared_reads: if cache.cargo.is_some() && cargo_error.is_none() {
            cache
                .undeclared_reads(&dir, member.as_deref(), &Default::default())
                .unwrap_or_default()
        } else {
            Vec::new()
        },
        undeclared_build_env: if cache.cargo.is_some() && cargo_error.is_none() {
            cache.undeclared_build_env(&dir).unwrap_or_default()
        } else {
            Vec::new()
        },
        why_uncached: match &cargo_error {
            _ if step.is_assume_role() => {
                Some("it takes on credentials, which are never cached".into())
            }
            Some(error) => Some(error.clone()),
            None => cache
                .why_disabled()
                .map(str::to_string)
                .or_else(|| no_inputs.clone()),
        },
        cached: cache.why_disabled().is_none() && cargo_error.is_none() && no_inputs.is_none(),
        cargo_error,
        outputs_in_inputs: cache
            .outputs_in_inputs(&dir, member.as_deref())
            .unwrap_or_default(),
        unmatched_inputs: unmatched_inputs(&cache, &dir, member.as_deref(), &excluded_inputs),
        excluded_inputs,
    }
}

/// One package of a `cache.cargo` closure, as `why` explains it.
fn describe_package(
    root: &Path,
    own: Option<&str>,
    package: &crate::cache::cargo::Package,
) -> String {
    let at = if package.dir.is_empty() {
        "."
    } else {
        &package.dir
    };
    let why = package.role();
    match owning_member(root, &package.dir).filter(|m| Some(m.as_str()) != own) {
        Some(owner) => format!(
            "{} ({at}) — {why}, owned by sub-workspace {owner}",
            package.name
        ),
        None => format!("{} ({at}) — {why}", package.name),
    }
}

/// The innermost ciabatta sub-workspace holding `rel`, if it isn't the root.
fn owning_member(root: &Path, rel: &str) -> Option<String> {
    let mut at = rel;
    while !at.is_empty() {
        if root.join(at).join(crate::config::CIABATTA_DIR).is_dir() {
            return Some(at.to_string());
        }
        at = at.rsplit_once('/').map(|(parent, _)| parent).unwrap_or("");
    }
    None
}

/// `dir` as the user would type it: relative to the project root, `.` for the
/// root itself, and absolute only when it lies outside the project entirely.
fn relative(root: &Path, dir: &Path) -> String {
    match dir.strip_prefix(root) {
        Ok(rel) if rel.as_os_str().is_empty() => ".".to_string(),
        Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
        Err(_) => dir.to_string_lossy().to_string(),
    }
}

// ─── Terminal summary ───────────────────────────────────────────────────────

/// The block `ciabatta run` prints before the first step: what is about to be
/// built, and what each of it depends on.
///
/// The point is that a run states its terms up front. A monorepo graph reaches
/// into packages nobody typed, reads files nobody listed, and keys on variables
/// nobody mentioned — and every one of those is a thing that can be wrong in a
/// way the build itself will never tell you about. Printing the summation costs
/// a directory walk and answers most of "why did that rebuild?" before it is
/// asked.
///
/// Returns `None` when there is nothing to say.
pub fn render(targets: &[TargetDeps], workflow: &str) -> Option<String> {
    if targets.is_empty() {
        return None;
    }

    let mut out = String::new();
    out.push_str(&format!(
        "Targets for '{workflow}' — {} to build\n",
        targets.len()
    ));

    let name_width = targets.iter().map(|t| label(t).len()).max().unwrap_or(0);

    for target in targets {
        out.push_str(&format!("  {:width$}", label(target), width = name_width));

        let mut notes: Vec<String> = Vec::new();
        if target.cached {
            notes.push(format!(
                "inputs {}",
                files_and_size(target.input_files, target.input_bytes)
            ));
            notes.push(format!(
                "outputs {}",
                files_and_size(target.output_files, target.output_bytes)
            ));
        } else if let Some(why) = &target.why_uncached {
            notes.push(format!("uncached — {why}"));
        }
        if !target.env.is_empty() {
            notes.push(format!("env {}", target.env.join(", ")));
        }
        if !target.needs.is_empty() {
            notes.push(format!("needs {}", target.needs.join(", ")));
        }

        out.push_str(&format!("  {}\n", notes.join(" · ")));

        // Only worth a line when it says something the target's own name
        // doesn't: an undeclared variable is a cache that can be wrong.
        let undeclared = target.undeclared_env();
        if target.cached && !undeclared.is_empty() {
            out.push_str(&format!(
                "  {:width$}  ⚠ tests {} in a condition without declaring {} in `cache.env`\n",
                "",
                undeclared.join(", "),
                if undeclared.len() == 1 { "it" } else { "them" },
                width = name_width
            ));
        }
    }

    Some(out)
}

/// A target's name, prefixed with its sub-workspace when it has one — the same
/// `<member>:<step>` spelling the graph drawing uses.
fn label(target: &TargetDeps) -> String {
    match (&target.workspace, target.name.contains(':')) {
        (Some(workspace), false) => format!("{workspace}:{}", target.name),
        _ => target.name.clone(),
    }
}

fn files_and_size(count: usize, bytes: u64) -> String {
    if count == 0 {
        return "none".to_string();
    }
    format!(
        "{count} file(s), {}",
        crate::cache::store::human_size(bytes)
    )
}

/// Collect and render in one go, for the caller that only wants the text.
///
/// `_vars` is the run's environment; it isn't needed to list dependencies, but
/// taking it keeps the call site symmetrical with the environment report next
/// to it and leaves room for value-aware reporting later.
pub fn report(
    config: &CiabattaConfig,
    root: &Path,
    workflow: &str,
    steps: &[RunStep],
    _vars: &HashMap<String, String>,
) -> Option<String> {
    render(&collect(config, root, steps), workflow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::CacheConfig;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ciab_deps_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, rel: &str, body: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    #[test]
    fn a_target_reports_all_five_of_its_dependencies() {
        let dir = scratch("five");
        write(&dir, "src/main.rs", "fn main() {}");
        write(&dir, "src/nested/deep/mod.rs", "// deep");
        write(&dir, "dist/app", "built");

        let config = CiabattaConfig {
            cache: Some(CacheConfig {
                enabled: Some(true),
                inputs: vec!["src".into()],
                outputs: vec!["dist/**/*".into()],
                env: vec!["PROFILE".into()],
                ..Default::default()
            }),
            ..Default::default()
        };

        let step = RunStep {
            name: "build".into(),
            run: Some("cargo build --release --target $TARGET".into()),
            when: vec!["TARGET != none".into()],
            needs: vec!["generate".into()],
            ..Default::default()
        };

        let deps = collect(&config, &dir, &[step]);
        let target = &deps[0];

        assert_eq!(
            target.commands,
            vec!["cargo build --release --target $TARGET"]
        );
        assert_eq!(
            target.input_files, 2,
            "a bare directory input must reach files nested below it"
        );
        assert_eq!(target.output_files, 1);
        assert_eq!(target.env, vec!["PROFILE".to_string()]);
        assert_eq!(target.needs, vec!["generate".to_string()]);
        assert!(target.cached);

        // The variable its condition tests but nobody declared: not in the
        // key, and so the one worth saying out loud. (`$TARGET` in the command
        // isn't read — only what the step names outright.)
        assert_eq!(target.undeclared_env(), vec!["TARGET"]);

        let text = render(&deps, "build").expect("a target to report");
        assert!(text.contains("build"));
        assert!(text.contains("needs generate"));
        assert!(text.contains("TARGET"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `why --all` exists to name the file that shouldn't be there, so the list
    /// has to be the same set the counts came from — and has to be absent when
    /// nobody asked, because a run summary carries one of these per step.
    #[test]
    fn the_file_lists_are_collected_only_when_asked_for() {
        let dir = scratch("detail");
        write(&dir, "src/main.rs", "fn main() {}");
        write(&dir, "src/nested/deep/mod.rs", "// deep");
        write(&dir, "dist/app", "built");

        let config = CiabattaConfig {
            cache: Some(CacheConfig {
                enabled: Some(true),
                inputs: vec!["src".into()],
                outputs: vec!["dist/**/*".into()],
                ..Default::default()
            }),
            ..Default::default()
        };
        let step = RunStep {
            name: "build".into(),
            run: Some("make".into()),
            ..Default::default()
        };

        let counted = &collect(&config, &dir, std::slice::from_ref(&step))[0];
        assert_eq!(counted.input_files, 2);
        assert!(
            counted.input_list.is_empty() && counted.output_list.is_empty(),
            "the default must not carry a monorepo's worth of paths"
        );

        let listed = &collect_with(&config, &dir, &[step], Detail::Files)[0];
        assert_eq!(listed.input_files, listed.input_list.len());
        assert_eq!(listed.output_files, listed.output_list.len());
        assert_eq!(
            listed
                .input_list
                .iter()
                .map(|f| f.path.as_str())
                .collect::<Vec<_>>(),
            vec!["src/main.rs", "src/nested/deep/mod.rs"],
            "in the order they are hashed into the key, nested files included"
        );
        assert_eq!(
            listed.input_bytes,
            listed.input_list.iter().map(|f| f.size).sum::<u64>()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_uncached_target_says_so_instead_of_counting_files() {
        let dir = scratch("uncached");
        write(&dir, "src/main.rs", "fn main() {}");

        let step = RunStep {
            name: "build".into(),
            run: Some("make".into()),
            ..Default::default()
        };
        let deps = collect(&CiabattaConfig::default(), &dir, &[step]);
        assert!(!deps[0].cached);
        assert!(deps[0].why_uncached.as_deref().unwrap().contains("off"));

        let text = render(&deps, "build").unwrap();
        assert!(text.contains("uncached"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A package's glob written relative to the package matches nothing at the
    /// root — the usual reason a target says "0 files" — and the fix is named.
    #[test]
    fn a_glob_written_from_the_package_is_caught_with_its_fix() {
        let dir = scratch("unmatched");
        write(&dir, "packages/api/src/lib.rs", "");
        write(&dir, "packages/api/target/out", "");
        let cache = crate::cache::CacheConfig {
            enabled: Some(true),
            inputs: vec![
                "src/**".into(),
                "packages/api/src/**".into(),
                "nowhere/**".into(),
                "packages/api/target/**".into(),
            ],
            exclude: vec!["packages/api/target".into()],
            ..Default::default()
        };
        let found = unmatched_inputs(&cache, &dir, Some("packages/api"), &[]);
        let globs: Vec<&str> = found.iter().map(|u| u.glob.as_str()).collect();
        assert_eq!(globs, ["src/**", "nowhere/**", "packages/api/target/**"]);
        assert_eq!(found[0].suggestion.as_deref(), Some("packages/api/src/**"));
        assert!(found[1].suggestion.is_none());
        assert!(found[2].reason.contains("left out"), "{}", found[2].reason);
        std::fs::remove_dir_all(&dir).ok();
    }
}

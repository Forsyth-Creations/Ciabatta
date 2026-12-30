//! The monorepo layer: sub-workspaces, their workflows, and the one graph that
//! ties them together.
//!
//! A monorepo accumulates scripts nobody owns, published somewhere nobody
//! remembers, that quietly depend on each other in ways nobody wrote down.
//! Ciabatta's answer is that every sub-workspace opts in with a `.ciabatta/`
//! directory (`ciabatta init --lib`) declaring three things: **who owns it**,
//! **what its workflows do**, and **which other sub-workspaces they need**.
//!
//! From those declarations `ciabatta build` — or any other workflow name —
//! resolves one cross-workspace graph, so a build that needs another package's
//! generated protobufs simply says so and gets them, in order, every time.
//!
//! * [`Workspace::discover`] finds the monorepo root and every member in it.
//! * [`graph`] compiles a named workflow into a single dependency graph.
//! * [`render`] draws that graph, and lists what's available across the repo.

pub mod bazel;
pub mod dangling;
pub mod edit;
pub mod graph;
pub mod lint;
pub mod render;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::config::{CIABATTA_DIR, CiabattaConfig, config_path, load_config_file};
use crate::run::RunStep;

/// Directory inside a member's `.ciabatta/` holding one file per workflow.
pub const WORKFLOWS_DIR: &str = "workflows";

/// How deep below the workspace root to look for members. Deep enough for the
/// usual `packages/<group>/<name>` layouts, shallow enough that scanning a
/// large repo stays instant.
const MAX_SCAN_DEPTH: usize = 6;

/// Directories never worth descending into when looking for members: build
/// output and dependency trees, which can hold thousands of files and never
/// contain a hand-written `.ciabatta/`.
const SKIP_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "vendor",
    "venv",
    ".venv",
    "__pycache__",
    "coverage",
    "tmp",
];

// ─── Schema ─────────────────────────────────────────────────────────────────

/// The `[workspace]` table of a member's `.ciabatta/ciabatta.toml`: what this
/// sub-workspace is, who to ask about it, and what it depends on.
///
/// ```toml
/// [workspace]
/// name        = "api"
/// description = "The public REST API"
/// owner       = "Henry Forsyth"
/// depends_on  = ["proto:generate", "common"]
/// requires    = ["cargo"]
/// ```
#[derive(Debug, Deserialize, Serialize, Clone, Default)]
pub struct WorkspaceMeta {
    /// This sub-workspace's name across the monorepo. Defaults to the directory
    /// name, which is usually what you'd have typed anyway.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// One line on what lives here. `ciabatta list` prints it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Who owns this sub-workspace — a name, handle, or team.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// Other sub-workspaces this one depends on, as `"<member>"` (their
    /// same-named workflow, when they have one) or `"<member>:<workflow>"` (one
    /// specific workflow). Applies to every workflow defined here, so the
    /// common case — "we need whatever `proto` does first" — is one line.
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    /// Free-form labels for search (`ciabatta list --search backend`).
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Tools every workflow here needs on `PATH`; see [`ToolSpec`].
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// How long a workflow may go unrun before it is reported stale (`"30d"`,
    /// `"6h"`). Read from the monorepo root and applied to every member, since
    /// "how long is too long" is a property of how the team works rather than
    /// of any one package. See [`crate::run::history`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale_after: Option<String>,
    /// How long a `ciabatta input` question waits for an answer before it
    /// takes its `--default`, or fails the step without one (`"5m"`, `"1h"`).
    /// Read from the monorepo root. Unset — the default — waits forever.
    /// See [`crate::run::input`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_timeout: Option<String>,
    /// How many of this workspace's workflow runs may go at once on this
    /// machine, across terminals and the daemon. Runs past the limit queue
    /// until one finishes. Read from the monorepo root. Unset is one at a
    /// time; `0` is no limit. See [`crate::run::slots`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_concurrent_runs: Option<usize>,
    /// Run every workflow as though `--prefetch` were passed: a `prefetch`
    /// node at the front of the graph downloads everything the run's registry
    /// pulls fetch into the pull cache before any other step starts. Read from
    /// the monorepo root. `--no-prefetch` turns it off for one run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefetch: Option<bool>,
    /// Where the outputs of an offloaded run land, relative to the root: each
    /// job's in a folder of its own, named for its execution number. Read
    /// from the monorepo root. Unset is `offloaded`. See [`crate::oven`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offload_dir: Option<String>,
    /// `.env` file path(s), relative to this sub-workspace, sourced before any
    /// of its workflows run.
    ///
    /// Unset means `.env` — the conventional thing needs no configuration.
    /// Setting it *replaces* that default rather than adding to it, which is
    /// what "use this file instead" has to mean for it to be useful.
    #[serde(default, deserialize_with = "crate::run::string_or_vec")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub env_file: Vec<String>,
    /// The checked-in template the `.env` is generated from when it's missing —
    /// conventionally `.env.default`.
    ///
    /// Required of any workspace whose builds declare `required_env`: those
    /// builds cannot run without those variables, and a repo that doesn't write
    /// down what they are is one a new person can't build. See
    /// [`crate::environment::files`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env_default: Option<String>,
    /// Environment variables applied to every step defined here, by value.
    ///
    /// **Deprecated since 0.6.4.** A workspace's config says what the
    /// workspace *is*; which values its variables take is the business of its
    /// `.env` — generated from the checked-in [`env_default`] template, and
    /// switched wholesale by an env profile — and which variables a workflow
    /// uses is the business of that workflow's `env` list. A value written
    /// here could be changed by neither, and overrode both. It still applies,
    /// with a note saying where it belongs; see [`warn_deprecated_env`].
    ///
    /// [`env_default`]: Self::env_default
    #[serde(default)]
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// Set on the monorepo root's own config when the root is only an umbrella
    /// (shared `[toolchain]` hints and the root `.env`) rather than a package of its own.
    #[serde(default)]
    #[serde(skip_serializing_if = "crate::format::is_false")]
    pub umbrella: bool,
}

/// One workflow: a named, described, owned set of steps — `build`, `test`,
/// `lint`, `deploy`, whatever the repo agrees on.
///
/// Written either as its own file in `.ciabatta/workflows/<name>.toml` (the
/// name comes from the filename) or inline as `[workflows.<name>]`.
///
/// ```toml
/// description = "Compile the service binary"
/// owner       = "Henry Forsyth"
/// needs       = ["proto:generate"]
///
/// [[steps]]
/// name        = "compile"
/// description = "cargo build --release"
/// run         = "cargo build --release"
/// requires    = ["cargo"]
/// timeout     = "10m"
/// ```
#[derive(Debug, Deserialize, Serialize, Clone, Default)]
pub struct Workflow {
    /// What running this workflow accomplishes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Who owns it. Falls back to the sub-workspace's owner.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// Workflows in other sub-workspaces that must finish first, on top of
    /// whatever `[workspace] depends_on` already declares. Same
    /// `"<member>"` / `"<member>:<workflow>"` spelling.
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    /// Tools this workflow needs on `PATH`, applied to all of its steps.
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// `.env` file path(s) relative to the sub-workspace, sourced before the
    /// graph runs.
    #[serde(default, deserialize_with = "crate::run::string_or_vec")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub env_file: Vec<String>,
    /// Variables that must be set and non-empty, or the run is refused up front.
    /// Their values key the cache (as a digest — this is where tokens go).
    /// `REQUIRED_ENV`, the spelling before 0.6.0, still reads.
    #[serde(default, rename = "required_env", alias = "REQUIRED_ENV")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub required_env: Vec<String>,
    /// The environment variables this workflow's steps use, by name.
    ///
    /// Names only, never values: which value a variable has is decided by the
    /// `.env` the run sources — and so by the env profile elected for it — or
    /// by the terminal. Writing a value here would be a second place to set
    /// it, and the one a profile can't switch. Unlike `required_env`, a
    /// variable listed here may be unset.
    ///
    /// Every one of them keys the cache, and the run page shows each with the
    /// value the run was started with: a build run with different variables is
    /// a different build.
    #[serde(default, deserialize_with = "env_names")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<String>,
    /// Free-form labels for search.
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// What this workflow's builds read and write, and whether to reuse the
    /// result.
    ///
    /// This lives here rather than in `ciabatta.yaml` because it describes the
    /// *build*, not the repository: the files a `build` reads are not the files
    /// a `test` reads, and a package with both had no way to say so while there
    /// was one section per config. A step may still narrow it further with its
    /// own `cache:`.
    ///
    /// The shared cache *server* (`cache.remote`) stays in `ciabatta.yaml` —
    /// that's one endpoint per checkout, not a property of any one build.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache: Option<crate::cache::CacheConfig>,
    /// The steps themselves — the same node type the run engine executes, so a
    /// workflow gets `needs`, `on_error` recovery, conditions, timeouts and
    /// persistence for free.
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<RunStep>,
    /// Workflows that have to be *running* for this one to finish: a mock API
    /// the integration tests call, a database container, a bundler in watch
    /// mode.
    ///
    /// Named the same way [`needs`](Self::needs) names things — `"<member>"`
    /// for that sub-workspace's workflow of this name, `"<member>:<workflow>"`
    /// for a specific one — because they are the same kind of thing: a target
    /// that already exists somewhere, declared once, in its own package, by
    /// whoever owns it.
    ///
    /// ```yaml
    /// needs:
    ///   - proto:generate     # must finish first
    /// background:
    ///   - mock-api:serve     # must be running; nothing waits for it
    ///
    /// steps:
    ///   - name: integration
    ///     run: yarn test:integration
    /// ```
    ///
    /// The difference from `needs` is the only difference: a `needs` target is
    /// waited for, a `background` target is merely started. Its steps **gate
    /// nothing**, so no mistake in one can hold a build up, and they are
    /// started in their own declared order before the first wave.
    ///
    /// They are stopped again once every stage has succeeded or failed. A mock
    /// API that outlived the test run it was started for would be holding its
    /// port when the next one began.
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub background: Vec<String>,
    /// Workflows to run once this run is over, whichever way it went: the
    /// clean-up, the report, the notification.
    ///
    /// Named the same way [`needs`](Self::needs) and
    /// [`background`](Self::background) name things.
    ///
    /// ```yaml
    /// after:
    ///   - db:teardown        # runs when the tests pass, and when they don't
    /// ```
    ///
    /// An after action starts once every other step has finished — succeeded,
    /// failed, or never got going — and is not held back by a failure the way
    /// a `needs` dependent is. It sees `CIABATTA_RUN_OUTCOME`, `succeeded` or
    /// `failed`, so one that only matters on a failure can say so with
    /// `when: env.CIABATTA_RUN_OUTCOME == failed`. Its own failure fails a run
    /// that had otherwise passed. A run that is *stopped* skips them: stopping
    /// means start nothing further.
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
    /// A label lining this workflow up with others that carry the same one,
    /// in the waves a graph is drawn in.
    ///
    /// Waves come from `needs` alone, which is right for running and not
    /// always for reading: the `lint` of three packages lands in three
    /// different waves when one package happens to have a longer chain ahead
    /// of it, though anyone looking at the graph thinks of them as one thing.
    /// Workflows sharing a `wave_grouping` start in the same wave where they
    /// can: each moves later, as a whole, to where the latest of them starts,
    /// and whatever waits on it moves with it.
    ///
    /// A preference, never a rule: no step is ever drawn before a step it
    /// needs, and the order the engine runs things in doesn't change.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wave_grouping: Option<String>,
}

/// A workflow's `env`: a list of variable names, or one name on its own.
///
/// A map — the shape before 0.6.4, which set values in the workflow file — is
/// refused with the way out spelled, rather than having its values silently
/// dropped, because a build that quietly lost its settings would be worse than
/// one that stops and says where they go now.
fn env_names<'de, D>(deserializer: D) -> std::result::Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Shape {
        One(String),
        Many(Vec<String>),
        Map(BTreeMap<String, serde_json::Value>),
    }
    match Shape::deserialize(deserializer)? {
        Shape::One(name) => Ok(vec![name]),
        Shape::Many(names) => Ok(names),
        Shape::Map(map) => {
            let names: Vec<&str> = map.keys().map(String::as_str).collect();
            Err(serde::de::Error::custom(format!(
                "a workflow's `env` is a list of variable names, not a map of values — \
                 write `env: [{}]` and set the values in the workspace's .env (or the \
                 .ciabatta/.env.<profile> it is copied from)",
                names.join(", ")
            )))
        }
    }
}

impl Workflow {
    /// Every key a workflow file may set at the top level.
    ///
    /// Maintained by hand alongside the fields above, and checked against them
    /// by a test, because serde's own list isn't reachable at runtime and the
    /// alternative — `deny_unknown_fields` — would turn a typo into a parse
    /// error phrased in serde's vocabulary rather than one that says which key
    /// was meant. `required_env` appears as it is written in the file, not as
    /// the field is spelled in Rust.
    /// Older spellings still read, and so still known: `REQUIRED_ENV` from
    /// before 0.6.0, when it was the only key written in capitals.
    pub const KEY_ALIASES: &'static [&'static str] = &["REQUIRED_ENV"];

    pub const KNOWN_KEYS: &'static [&'static str] = &[
        "description",
        "owner",
        "needs",
        "requires",
        "env_file",
        "required_env",
        "REQUIRED_ENV",
        "env",
        "tags",
        "cache",
        "steps",
        "background",
        "after",
        "wave_grouping",
    ];
}

/// How to satisfy a build tool a workflow declares in `requires`.
///
/// ```toml
/// [toolchain.protoc]
/// hint  = "brew install protobuf"
/// check = "protoc --version"
/// ```
///
/// Declared once at the monorepo root and inherited by every member, so
/// "install X" is written down where the person hitting the error will see it.
#[derive(Debug, Deserialize, Serialize, Clone, Default)]
pub struct ToolSpec {
    /// The command that installs it, printed verbatim when it's missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// An alternative way to detect the tool when a bare `PATH` lookup won't
    /// do (a plugin, a specific version). Run through the shell; a zero exit
    /// means present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
    /// What the tool is for, in one line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

// ─── Discovery ──────────────────────────────────────────────────────────────

/// One sub-workspace: a directory that opted in with its own `.ciabatta/`.
#[derive(Debug, Clone)]
pub struct Member {
    /// The name other members refer to it by.
    pub name: String,
    /// Absolute path to the sub-workspace directory (the one holding
    /// `.ciabatta/`).
    pub dir: PathBuf,
    /// Its path relative to the monorepo root — what the graph shows, and what
    /// step `cwd`s are expressed as.
    pub rel: String,
    /// The `[workspace]` table, defaulted when the member didn't write one.
    pub meta: WorkspaceMeta,
    /// Its full config, so registries and workflows stay available to `push`
    /// steps and `ciabatta list`.
    pub config: CiabattaConfig,
    /// Its workflows by name, from `.ciabatta/workflows/*.toml` and
    /// `[workflows.<name>]` together.
    pub workflows: BTreeMap<String, Workflow>,
}

impl Member {
    /// Who to ask about this sub-workspace, or a nudge to write it down.
    pub fn owner(&self) -> &str {
        self.meta.owner.as_deref().unwrap_or("unowned")
    }

    /// Whether this member defines a workflow by that name.
    pub fn has_workflow(&self, name: &str) -> bool {
        self.workflows.contains_key(name)
    }
}

/// Each member's dependencies according to Bazel, or why Bazel couldn't say.
type BazelAnswer = Result<bazel::Bazel, String>;

/// A whole monorepo: its root, its members, and the toolchain hints they share.
#[derive(Debug, Clone)]
pub struct Workspace {
    /// The monorepo root every member path is relative to.
    pub root: PathBuf,
    /// Every sub-workspace found beneath it, sorted by path so output is
    /// stable between runs and machines.
    pub members: Vec<Member>,
    /// The root's own `[workspace]` table, umbrella or not.
    ///
    /// An umbrella root isn't a member — it isn't a package — but it is still a
    /// level every run searches its environment through, so its config has to
    /// be reachable. See [`crate::run::with_env_levels`].
    pub root_meta: WorkspaceMeta,
    /// `[toolchain]` entries, merged root-first so a member may add its own.
    pub toolchain: BTreeMap<String, ToolSpec>,
    /// The umbrella root's `[workspace.env]`: the standard variables the whole
    /// monorepo agrees on, inherited by every member's every step.
    ///
    /// This is the "one set of variables everyone can count on" a monorepo
    /// otherwise re-declares in each package and then lets drift. A member — or
    /// a single step — can still override any of them locally.
    pub env: BTreeMap<String, String>,
    /// The root config's `build_backend`: whether the edges between
    /// sub-workspaces come from their declarations, from Bazel, or both.
    pub build_backend: bazel::BuildBackend,
    /// The root config's `sha_without_comments`: whether source files are
    /// keyed on without their comments.
    pub sha_without_comments: bool,
    /// What Bazel said, once asked — at most once per loaded workspace, and
    /// only when the graph is actually compiled. Shared by clones.
    bazel_deps: std::sync::Arc<std::sync::OnceLock<BazelAnswer>>,
}

impl Workspace {
    /// Find the monorepo root from `start` and load every member in it.
    pub fn discover(start: &Path) -> Result<Self> {
        let root = find_workspace_root(start).ok_or_else(|| {
            anyhow::anyhow!(
                "No ciabatta workspace found at or above '{}'.\n\
                 Run `ciabatta init --lib` in a package to opt it in.",
                start.display()
            )
        })?;
        Self::load(&root)
    }

    /// Load the workspace rooted at `root`.
    pub fn load(root: &Path) -> Result<Self> {
        let mut members: Vec<Member> = Vec::new();
        for dir in Self::member_dirs_under(root)? {
            members.push(load_member(root, &dir)?);
        }
        let workspace = Self::assemble(root, members);
        workspace.check_unique_names()?;
        Ok(workspace)
    }

    /// Load what can be loaded, and say what couldn't: a workspace of every
    /// member whose config parses, and each one that didn't with its error.
    ///
    /// [`Self::load`] stops at the first broken file, which is right for a run
    /// — it can't run half a graph — and wrong for `ciabatta self lint`,
    /// whose job is to list every broken thing at once. Duplicate names are
    /// returned as a problem too, rather than refusing the whole workspace.
    pub fn load_lenient(root: &Path) -> Result<(Self, Vec<(PathBuf, anyhow::Error)>)> {
        let mut members: Vec<Member> = Vec::new();
        let mut broken: Vec<(PathBuf, anyhow::Error)> = Vec::new();
        for dir in Self::member_dirs_under(root)? {
            match load_member(root, &dir) {
                Ok(member) => members.push(member),
                Err(e) => broken.push((dir, e)),
            }
        }
        let workspace = Self::assemble(root, members);
        if let Err(e) = workspace.check_unique_names() {
            broken.push((root.to_path_buf(), e));
        }
        Ok((workspace, broken))
    }

    fn member_dirs_under(root: &Path) -> Result<Vec<PathBuf>> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        collect_member_dirs(root, 0, &mut dirs)?;
        dirs.sort();
        Ok(dirs)
    }

    /// The workspace made of these members, in path order.
    fn assemble(root: &Path, loaded: Vec<Member>) -> Self {
        let mut members: Vec<Member> = Vec::new();
        let mut toolchain: BTreeMap<String, ToolSpec> = BTreeMap::new();
        let mut env: BTreeMap<String, String> = BTreeMap::new();
        let mut root_meta = WorkspaceMeta::default();
        let mut build_backend = bazel::BuildBackend::default();
        let mut sha_without_comments = false;

        for member in loaded {
            if member.rel == "." {
                root_meta = member.meta.clone();
                build_backend = member.config.build_backend.unwrap_or_default();
                sha_without_comments = member.config.sha_without_comments;
            }
            // Root-level toolchain entries land first and are the ones a member
            // may then specialize, so iterate in path order and let later
            // (deeper) definitions win for their own tools.
            for (tool, spec) in &member.config.toolchain {
                toolchain.insert(tool.clone(), spec.clone());
            }
            // An umbrella root contributes its toolchain and its standard
            // variables, and nothing else: it isn't a package, so it shouldn't
            // show up as one.
            if member.meta.umbrella {
                env.extend(member.meta.env.clone());
                continue;
            }
            members.push(member);
        }

        Workspace {
            root: root.to_path_buf(),
            members,
            root_meta,
            toolchain,
            env,
            build_backend,
            sha_without_comments,
            bazel_deps: Default::default(),
        }
    }

    /// Each sub-workspace's dependencies according to Bazel, by member name.
    ///
    /// Asked once per loaded workspace (and remembered between loads until a
    /// `BUILD` file changes — see [`bazel::member_dependencies`]). An error
    /// is an error every time it's asked, not just the first.
    pub fn bazel_dependencies(&self) -> Result<&BTreeMap<String, Vec<String>>> {
        self.bazel().map(|b| &b.member_deps)
    }

    /// Everything Bazel said about this workspace — its targets, their edges,
    /// and which sub-workspace owns which.
    pub fn bazel(&self) -> Result<&bazel::Bazel> {
        let answer = self.bazel_deps.get_or_init(|| {
            let members: Vec<(String, PathBuf)> = self
                .members
                .iter()
                .map(|m| (m.name.clone(), m.dir.clone()))
                .collect();
            bazel::load(&self.root, &members).map_err(|e| format!("{e:#}"))
        });
        answer.as_ref().map_err(|e| anyhow::anyhow!("{e}"))
    }

    /// Answer for Bazel without running it.
    #[cfg(test)]
    pub(crate) fn assume_bazel_dependencies(&self, deps: BTreeMap<String, Vec<String>>) {
        let _ = self.bazel_deps.set(Ok(bazel::Bazel {
            member_deps: deps,
            ..Default::default()
        }));
    }

    /// Answer for Bazel with this `--output=graph` text, as though the Bazel
    /// workspace were the monorepo root.
    #[cfg(test)]
    pub(crate) fn assume_bazel_graph(&self, text: &str) {
        let owners = self
            .members
            .iter()
            .map(|m| (m.name.clone(), m.rel.clone()))
            .collect();
        let _ = self.bazel_deps.set(Ok(bazel::Bazel::from_graph(
            bazel::parse_graph(text),
            owners,
        )));
    }

    /// What `member` depends on as far as this workspace's `build_backend`
    /// is concerned, in `depends_on` spelling: what it declares, what Bazel
    /// says, or both. For showing; the graph compiler reads the two directly.
    pub fn effective_depends_on(&self, member: &Member) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if self.build_backend.uses_declarations() {
            out.extend(member.meta.depends_on.iter().cloned());
        }
        if self.build_backend.uses_bazel()
            && let Ok(deps) = self.bazel_dependencies()
        {
            for dep in deps.get(&member.name).into_iter().flatten() {
                if !out.contains(dep) {
                    out.push(dep.clone());
                }
            }
        }
        out
    }

    /// Look up a member by name.
    pub fn member(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.name == name)
    }

    /// The sub-workspace `dir` sits in, when it's a member below the root
    /// that defines one of `workflows` — the package somebody `cd`ed into to
    /// build just that package.
    ///
    /// The innermost member wins, so a package nested in another is its own.
    /// The root never counts: running from the top means the whole monorepo,
    /// and so does a member that doesn't define the workflow — there would be
    /// nothing of its own to scope the run to.
    pub fn member_scope(&self, dir: &Path, workflows: &[String]) -> Option<&Member> {
        let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        self.members
            .iter()
            .filter(|m| m.rel != ".")
            .filter(|m| {
                let own = m.dir.canonicalize().unwrap_or_else(|_| m.dir.clone());
                dir.starts_with(own)
            })
            .max_by_key(|m| m.dir.components().count())
            .filter(|m| workflows.iter().any(|w| m.has_workflow(w)))
    }

    /// Every distinct workflow name defined anywhere in the monorepo, sorted —
    /// the answer to "what can I actually run here?".
    pub fn workflow_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .members
            .iter()
            .flat_map(|m| m.workflows.keys().cloned())
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// The members that define a workflow of this name.
    pub fn providers(&self, workflow: &str) -> Vec<&Member> {
        self.members
            .iter()
            .filter(|m| m.has_workflow(workflow))
            .collect()
    }

    /// The install hint for a tool, when the repo documented one.
    pub fn hint(&self, tool: &str) -> Option<&str> {
        self.toolchain.get(tool).and_then(|t| t.hint.as_deref())
    }

    /// Two members answering to the same name would make every `depends_on`
    /// referring to it ambiguous, so refuse the whole workspace and say which
    /// directories collided.
    fn check_unique_names(&self) -> Result<()> {
        let mut seen: HashSet<&str> = HashSet::new();
        for member in &self.members {
            if !seen.insert(member.name.as_str()) {
                let dirs: Vec<&str> = self
                    .members
                    .iter()
                    .filter(|m| m.name == member.name)
                    .map(|m| m.rel.as_str())
                    .collect();
                bail!(
                    "Two sub-workspaces are both named '{}' ({}).\n\
                     Give one of them a different [workspace] name in its .ciabatta/ciabatta.toml.",
                    member.name,
                    dirs.join(" and ")
                );
            }
        }
        Ok(())
    }
}

/// Find the monorepo root: the git repository root when there is one (every
/// member of the repo is then in scope), otherwise the highest ancestor that
/// has a `.ciabatta/` directory.
///
/// The git root wins even when it has no `.ciabatta/` of its own — running
/// `ciabatta build` from inside one package should still see its siblings,
/// which is the entire point of a monorepo-wide graph.
///
/// Only a `.ciabatta/` that holds a project counts — a config or a workflows
/// directory. The daemon keeps its own state in `~/.ciabatta/`, and counting
/// that made every project under the home directory that isn't a git checkout
/// (`ciabatta init --example`, for one) resolve to the home directory itself:
/// its run history was written there, and editors looked for it there.
pub fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    let start = std::fs::canonicalize(start).unwrap_or_else(|_| start.to_path_buf());
    let mut highest_ciabatta: Option<PathBuf> = None;
    let mut git_root: Option<PathBuf> = None;

    let mut current = start.clone();
    loop {
        if holds_project(&current) {
            highest_ciabatta = Some(current.clone());
        }
        if current.join(".git").exists() && git_root.is_none() {
            git_root = Some(current.clone());
        }
        if !current.pop() {
            break;
        }
    }

    git_root.or(highest_ciabatta)
}

/// Whether `dir/.ciabatta/` describes a project, rather than being ciabatta's
/// own state directory (or an empty one left behind).
fn holds_project(dir: &Path) -> bool {
    let ciabatta = dir.join(CIABATTA_DIR);
    ciabatta.is_dir()
        && (crate::config::config_path(dir).is_some() || ciabatta.join("workflows").is_dir())
}

/// Every directory at or below `root` that holds a ciabatta config, in path
/// order — the sub-workspaces a build would load.
///
/// Public because migration has to cover exactly the set of files discovery
/// covers: a converter that finds fewer files than the loader does leaves a
/// repo half-migrated in a way nobody notices until a build.
pub fn member_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let _ = collect_member_dirs(root, 0, &mut dirs);
    dirs.sort();
    dirs
}

/// Walk down from `dir` collecting every directory that holds a ciabatta
/// config. Nested members are allowed, so the walk keeps descending past one it
/// just found.
fn collect_member_dirs(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) -> Result<()> {
    if config_path(dir).is_some() {
        out.push(dir.to_path_buf());
    }
    if depth >= MAX_SCAN_DEPTH {
        return Ok(());
    }

    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        // An unreadable directory (permissions, a broken symlink) shouldn't
        // sink the whole scan — there may be perfectly good members elsewhere.
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        // Hidden directories never hold a member: `.ciabatta` is looked for on
        // the parent, not descended into.
        // Nor do Bazel's `bazel-*` convenience links, which point into its
        // output base: a walk through one is a walk through every external
        // repository the build has ever fetched.
        if name.starts_with('.') || name.starts_with("bazel-") || SKIP_DIRS.contains(&name) {
            continue;
        }
        collect_member_dirs(&path, depth + 1, out)?;
    }
    Ok(())
}

/// Load one member: its config, its `[workspace]` identity, and its workflows.
fn load_member(root: &Path, dir: &Path) -> Result<Member> {
    let config_file = config_path(dir).ok_or_else(|| {
        anyhow::anyhow!("No ciabatta config in {}", dir.join(CIABATTA_DIR).display())
    })?;
    let config = load_config_file(&config_file)?;
    let meta = config.workspace.clone().unwrap_or_default();
    warn_deprecated_env(&meta, &config_file);

    let rel = dir
        .strip_prefix(root)
        .unwrap_or(dir)
        .to_string_lossy()
        .replace('\\', "/");
    let rel = if rel.is_empty() { ".".to_string() } else { rel };

    let name = meta
        .name
        .clone()
        .or_else(|| {
            dir.file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| rel.clone());
    check_member_name(&name, meta.name.is_some(), &config_file)?;

    let workflows = load_workflows(dir, &config, &name)?;

    Ok(Member {
        name,
        dir: dir.to_path_buf(),
        rel,
        meta,
        config,
        workflows,
    })
}

/// Say, once per file, that a config still sets `workspace.env` — and what
/// to write instead, with the file's own variables in it.
fn warn_deprecated_env(meta: &WorkspaceMeta, config_file: &Path) {
    if meta.env.is_empty() {
        return;
    }
    let key = format!("workspace.env:{}", config_file.display());
    crate::format::note_once(&key, || {
        let template = meta.env_default.as_deref().unwrap_or(".env.default");
        let lines: Vec<String> = meta.env.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let names: Vec<&str> = meta.env.keys().map(String::as_str).collect();
        format!(
            "{} sets `workspace.env`, which is deprecated — a workspace shouldn't define \
             its variables' values. The values still apply for now. Move them into the \
             workspace's {template} (the .env template, see `env_default`) or an env \
             profile (.ciabatta/.env.<name>):\n    {}\nand have the workflows that use \
             them list them by name: `env: [{}]`.",
            config_file.to_string_lossy().replace('\\', "/"),
            lines.join("\n    "),
            names.join(", "),
        )
    });
}

/// The character that joins a sub-workspace to a step or workflow name:
/// `api:compile`, `api:build:compile`.
pub const NAME_SEPARATOR: char = ':';

/// Refuse a sub-workspace name that contains the separator.
///
/// `:` is how every step is addressed — `api:compile` is the `compile` step
/// of `api` — so a workspace called `api:v2` would make `api:v2:compile`
/// mean either `compile` in `api:v2` or the `v2:compile` sub-workflow of
/// `api`. The name is refused here, where it is read, rather than left to
/// produce a graph that resolves the wrong way.
fn check_member_name(name: &str, declared: bool, config_file: &Path) -> Result<()> {
    if !name.contains(NAME_SEPARATOR) {
        return Ok(());
    }
    if declared {
        bail!(
            "The workspace name '{name}' in {} contains '{NAME_SEPARATOR}', which ciabatta \
             reserves for addressing steps and sub-workflows (`{}:build`).\n\
             Pick a name without it — `{}`, say.",
            config_file.display(),
            name.split(NAME_SEPARATOR).next().unwrap_or(name),
            name.replace(NAME_SEPARATOR, "-"),
        )
    }
    bail!(
        "The directory '{name}' would give its workspace a name containing \
         '{NAME_SEPARATOR}', which ciabatta reserves for addressing steps and \
         sub-workflows.\n\
         Set `workspace.name` in {} to a name without it — `{}`, say.",
        config_file.display(),
        name.replace(NAME_SEPARATOR, "-"),
    )
}

/// Collect a member's workflows from both places they can be written: one file
/// per workflow under `.ciabatta/workflows/`, and inline `workflows:` entries
/// in its `ciabatta.yaml`.
///
/// A name defined in both is an error rather than a silent precedence rule —
/// two definitions of "build" that drift apart is the exact confusion this tool
/// exists to remove.
fn load_workflows(
    dir: &Path,
    config: &CiabattaConfig,
    member: &str,
) -> Result<BTreeMap<String, Workflow>> {
    let mut workflows: BTreeMap<String, Workflow> = config
        .workflows
        .iter()
        .map(|(name, workflow)| (name.clone(), workflow.clone()))
        .collect();

    let workflow_dir = dir.join(CIABATTA_DIR).join(WORKFLOWS_DIR);

    for path in crate::format::config_files_in(&workflow_dir) {
        let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        // No `.context()` naming the file: `format::load` already opens its
        // error with the path, and a wrapper repeating it pushed the quoted
        // line and the caret down under a "Caused by:" where they read as
        // incidental detail rather than as the answer.
        let workflow: Workflow = crate::format::load(&path)?;
        check_workflow_keys(&path)?;

        if config.workflows.contains_key(name) {
            bail!(
                "Sub-workspace '{}' defines the workflow '{}' twice: in {} and under \
                 `workflows:` in its ciabatta config. Keep one.",
                member,
                name,
                path.display(),
            );
        }
        workflows.insert(name.to_string(), workflow);
    }

    Ok(workflows)
}

/// Reject a workflow file that sets a top-level key ciabatta has no field for.
///
/// Serde ignores unknown keys, which for a hand-written config means a typo is
/// a silent no-op: `step:` for `steps:` parsed cleanly, produced a workflow
/// with nothing in it, and failed several layers later complaining that the
/// workflow had no steps — a true statement that sends you to look at the one
/// part of the file that was fine.
///
/// Only YAML files are checked. A TOML workflow predates 0.2.0 by definition,
/// and breaking one over a key it has always been allowed to carry would be a
/// poor trade for a check aimed at files being written today.
fn check_workflow_keys(path: &Path) -> Result<()> {
    if crate::format::Format::of_path(path) != crate::format::Format::Yaml {
        return Ok(());
    }
    let Ok(content) = std::fs::read_to_string(path) else {
        return Ok(());
    };

    let unknown = crate::format::diagnose::unknown_keys(&content, Workflow::KNOWN_KEYS);
    if unknown.is_empty() {
        return Ok(());
    }

    // `name:` is the one unknown key worth answering specifically. It is the
    // obvious thing to write at the top of a workflow file, it is what the
    // other CI formats use, and the generic "did you mean" has nothing close
    // to suggest — so the answer has to be where the name actually comes from.
    if let Some(entry) = unknown.iter().find(|entry| entry.key == "name") {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("build");
        bail!(
            "{} sets `name:` on line {}, which ciabatta ignores.\n\n\
             A workflow file is named by its filename — this one defines the \
             workflow `{stem}`, whatever `name:` says. Rename the file to rename \
             the workflow, and delete the key.",
            path.display(),
            entry.line,
        );
    }

    // "Did you mean" offers the current spellings only — an old alias still
    // reads, but it is not what anybody should be told to write.
    let current: Vec<&str> = Workflow::KNOWN_KEYS
        .iter()
        .filter(|key| !Workflow::KEY_ALIASES.contains(key))
        .copied()
        .collect();
    bail!(
        "{}",
        crate::format::diagnose::unknown_key_report(path, &content, &unknown, &current)
    )
}

/// The workflow names declared as files in `dir` (`<name>.yaml`).
///
/// Used where only the names matter and loading each file would be wasted work
/// — `ciabatta cache init` deciding which workflow it is describing, say.
pub fn workflow_names_in(dir: &Path) -> Vec<String> {
    crate::format::config_files_in(dir)
        .into_iter()
        .filter_map(|path| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_string)
        })
        .collect()
}

// ─── Toolchain checks ───────────────────────────────────────────────────────

/// Whether an executable of this name is on `PATH`.
///
/// On Windows a bare name won't be found without its extension, so the usual
/// `PATHEXT` suffixes are tried too.
pub fn tool_on_path(tool: &str) -> bool {
    let tool = tool.trim();
    if tool.is_empty() {
        return true;
    }
    // An absolute or relative path is checked as given rather than searched.
    if tool.contains('/') || tool.contains('\\') {
        return Path::new(tool).is_file();
    }

    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".to_string())
            .split(';')
            .map(|e| e.to_string())
            .collect()
    } else {
        vec![String::new()]
    };

    std::env::split_paths(&path).any(|dir| {
        exts.iter()
            .any(|ext| is_executable_file(&dir.join(format!("{tool}{ext}"))))
    })
}

#[cfg(unix)]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

/// The `[toolchain]` install hints reachable from `root`, as tool → hint.
///
/// Used by the run engine's preflight, which has a project root but no loaded
/// workspace; a repo without one simply has no hints to offer.
pub fn toolchain_hints(root: &Path) -> BTreeMap<String, String> {
    let mut hints = BTreeMap::new();
    let Some(ws_root) = find_workspace_root(root) else {
        return hints;
    };
    let Ok(workspace) = Workspace::load(&ws_root) else {
        return hints;
    };
    for (tool, spec) in &workspace.toolchain {
        if let Some(hint) = &spec.hint {
            hints.insert(tool.clone(), hint.clone());
        }
    }
    hints
}

/// A build tool a workflow needs but this machine doesn't have.
#[derive(Debug, Clone)]
pub struct MissingTool {
    pub tool: String,
    /// How to install it, when the repo wrote it down.
    pub hint: Option<String>,
    /// The graph nodes that need it, so it's clear what won't run without it.
    pub needed_by: Vec<String>,
}

/// Check every tool the given steps require, resolving hints from `workspace`.
///
/// Reports all of them together: finding out about three missing tools one
/// failed build at a time is precisely the experience worth avoiding.
pub fn missing_tools(workspace: &Workspace, steps: &[RunStep]) -> Vec<MissingTool> {
    let mut missing: Vec<MissingTool> = Vec::new();
    for step in steps {
        for tool in &step.requires {
            if let Some(entry) = missing.iter_mut().find(|m| &m.tool == tool) {
                entry.needed_by.push(step.name.clone());
                continue;
            }
            if tool_present(workspace, tool) {
                continue;
            }
            missing.push(MissingTool {
                tool: tool.clone(),
                hint: workspace.hint(tool).map(str::to_string),
                needed_by: vec![step.name.clone()],
            });
        }
    }
    missing
}

/// Whether a tool counts as installed: a `[toolchain.<tool>] check` command
/// when one is configured, otherwise a plain `PATH` lookup.
fn tool_present(workspace: &Workspace, tool: &str) -> bool {
    if let Some(check) = workspace
        .toolchain
        .get(tool)
        .and_then(|t| t.check.as_deref())
    {
        return std::process::Command::new(if cfg!(windows) { "cmd" } else { "sh" })
            .args(if cfg!(windows) { ["/C"] } else { ["-c"] })
            .arg(check)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    }
    tool_on_path(tool)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a throwaway monorepo on disk and load it.
    #[test]
    fn the_daemons_state_directory_is_not_a_workspace_root() {
        // A home directory holding the daemon's `~/.ciabatta/`, and a project
        // under it that isn't a git checkout.
        let home = scratch("state_dir_home");
        std::fs::create_dir_all(home.join(".ciabatta/runs")).unwrap();
        std::fs::write(home.join(".ciabatta/daemon.json"), "{}").unwrap();
        let project = home.join("example");
        std::fs::create_dir_all(project.join(".ciabatta")).unwrap();
        std::fs::write(project.join(".ciabatta/ciabatta.yaml"), "workspace: {}\n").unwrap();
        std::fs::create_dir_all(project.join("packages/api")).unwrap();

        let found = find_workspace_root(&project.join("packages/api")).unwrap();
        assert_eq!(found, project.canonicalize().unwrap());
        let _ = std::fs::remove_dir_all(&home);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ciab_ws_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Write a member whose config is in the pre-0.2.0 format. Most fixtures
    /// here are TOML, which keeps the back-compat reader exercised by every
    /// discovery test rather than by one token case.
    fn write_member(root: &Path, rel: &str, config: &str) -> PathBuf {
        write_member_as(root, rel, "ciabatta.toml", config)
    }

    fn write_member_as(root: &Path, rel: &str, file: &str, config: &str) -> PathBuf {
        let dir = root.join(rel);
        std::fs::create_dir_all(dir.join(CIABATTA_DIR)).unwrap();
        std::fs::write(dir.join(CIABATTA_DIR).join(file), config).unwrap();
        dir
    }

    fn write_workflow(member: &Path, name: &str, body: &str) {
        write_workflow_as(member, &format!("{name}.toml"), body);
    }

    fn write_workflow_as(member: &Path, file: &str, body: &str) {
        let dir = member.join(CIABATTA_DIR).join(WORKFLOWS_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file), body).unwrap();
    }

    /// `cd packages/api && ciabatta build` is `ciabatta build --only api`:
    /// the innermost member defining the workflow, never the root, and nothing
    /// when the member has no such workflow of its own.
    #[test]
    fn a_run_from_inside_a_package_is_scoped_to_it() {
        let root = scratch("member_scope");
        write_member_as(
            &root,
            ".",
            "ciabatta.yaml",
            "workspace:\n  umbrella: true\n",
        );
        let api = write_member_as(
            &root,
            "packages/api",
            "ciabatta.yaml",
            "workspace:\n  name: api\n",
        );
        write_workflow_as(
            &api,
            "build.yaml",
            "steps:\n  - name: compile\n    run: echo api\n",
        );
        let web = write_member_as(
            &root,
            "packages/web",
            "ciabatta.yaml",
            "workspace:\n  name: web\n",
        );
        write_workflow_as(
            &web,
            "test.yaml",
            "steps:\n  - name: unit\n    run: echo web\n",
        );
        std::fs::create_dir_all(api.join("src/deep")).unwrap();

        let ws = Workspace::load(&root).unwrap();
        let build = vec!["build".to_string()];
        let scope = |dir: &Path| ws.member_scope(dir, &build).map(|m| m.name.clone());

        assert_eq!(scope(&api), Some("api".to_string()));
        assert_eq!(scope(&api.join("src/deep")), Some("api".to_string()));
        assert_eq!(scope(&root), None, "the root means the whole monorepo");
        assert_eq!(scope(&web), None, "web has no build of its own");
        assert_eq!(
            ws.member_scope(&web, &["build".to_string(), "test".to_string()])
                .map(|m| m.name.as_str()),
            Some("web")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The format ciabatta writes from 0.2.0. Discovery, workflow loading and
    /// the `depends_on` wiring must all behave identically to the TOML fixtures
    /// the rest of this module uses.
    #[test]
    fn discovers_yaml_members_and_workflows() {
        let root = scratch("discover_yaml");
        let api = write_member_as(
            &root,
            "packages/api",
            "ciabatta.yaml",
            "workspace:\n  name: api\n  owner: Ada\n  depends_on: [proto]\n",
        );
        write_workflow_as(
            &api,
            "build.yaml",
            "description: Build the API\nsteps:\n  - name: compile\n    run: cargo build\n",
        );
        write_member_as(
            &root,
            "packages/proto",
            "ciabatta.yml",
            "workspace:\n  name: proto\n",
        );

        let ws = Workspace::load(&root).unwrap();
        let names: Vec<&str> = ws.members.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, vec!["api", "proto"]);

        let api = ws.member("api").unwrap();
        assert_eq!(api.owner(), "Ada");
        assert_eq!(api.meta.depends_on, vec!["proto".to_string()]);
        let build = api.workflows.get("build").expect("build workflow loaded");
        assert_eq!(build.description.as_deref(), Some("Build the API"));
        assert_eq!(build.steps.len(), 1);
        assert_eq!(build.steps[0].run.as_deref(), Some("cargo build"));
    }

    /// A member mid-migration has both files; the YAML one is the config.
    #[test]
    fn yaml_wins_over_a_leftover_toml_config() {
        let root = scratch("both_formats");
        let dir = root.join("pkg");
        std::fs::create_dir_all(dir.join(CIABATTA_DIR)).unwrap();
        std::fs::write(
            dir.join(CIABATTA_DIR).join("ciabatta.toml"),
            "[workspace]\nname = \"old\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join(CIABATTA_DIR).join("ciabatta.yaml"),
            "workspace:\n  name: new\n",
        )
        .unwrap();

        let ws = Workspace::load(&root).unwrap();
        let names: Vec<&str> = ws.members.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, vec!["new"], "the migrated file must win");
    }

    #[test]
    fn discovers_members_and_their_workflows() {
        let root = scratch("discover");
        let api = write_member(
            &root,
            "packages/api",
            "[workspace]\nname = \"api\"\nowner = \"Ada\"\ndepends_on = [\"proto\"]\n",
        );
        write_workflow(
            &api,
            "build",
            "description = \"Build the API\"\n[[steps]]\nname = \"compile\"\nrun = \"cargo build\"\n",
        );
        let proto = write_member(&root, "packages/proto", "[workspace]\nname = \"proto\"\n");
        write_workflow(
            &proto,
            "build",
            "[[steps]]\nname = \"generate\"\nrun = \"protoc\"\n",
        );
        // Build output must not be scanned, even when it looks like a member.
        write_member(&root, "packages/api/target/junk", "[workspace]\n");

        let ws = Workspace::load(&root).unwrap();
        let names: Vec<&str> = ws.members.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, vec!["api", "proto"]);
        assert_eq!(ws.workflow_names(), vec!["build".to_string()]);
        assert_eq!(ws.member("api").unwrap().owner(), "Ada");
        assert_eq!(
            ws.member("api").unwrap().workflows["build"]
                .description
                .as_deref(),
            Some("Build the API")
        );
        assert_eq!(ws.member("api").unwrap().rel, "packages/api");

        std::fs::remove_dir_all(&root).ok();
    }

    /// `:` addresses steps (`api:compile`), so a workspace may not use it in
    /// its own name — that would make `api:v2:compile` ambiguous.
    #[test]
    fn a_workspace_name_with_a_colon_is_refused() {
        let root = scratch("colon");
        write_member_as(
            &root,
            "api",
            "ciabatta.yaml",
            "workspace:\n  name: \"api:v2\"\n",
        );

        let err = format!("{:#}", Workspace::load(&root).unwrap_err());
        assert!(err.contains("'api:v2'"), "{err}");
        assert!(
            err.contains("api-v2"),
            "the error suggests a usable name: {err}"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn member_name_defaults_to_its_directory() {
        let root = scratch("defaultname");
        write_member(&root, "libs/common", "[workspace]\nowner = \"Team\"\n");
        let ws = Workspace::load(&root).unwrap();
        assert_eq!(ws.members[0].name, "common");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn duplicate_member_names_are_refused() {
        let root = scratch("dupes");
        write_member(&root, "a/thing", "[workspace]\nname = \"thing\"\n");
        write_member(&root, "b/thing", "[workspace]\nname = \"thing\"\n");
        let err = Workspace::load(&root).unwrap_err().to_string();
        assert!(err.contains("both named 'thing'"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_workflow_defined_twice_is_refused() {
        let root = scratch("twice");
        let m = write_member(
            &root,
            "api",
            "[workspace]\nname = \"api\"\n\n[workflows.build]\n[[workflows.build.steps]]\nname = \"a\"\nrun = \"true\"\n",
        );
        write_workflow(&m, "build", "[[steps]]\nname = \"b\"\nrun = \"true\"\n");
        let err = Workspace::load(&root).unwrap_err().to_string();
        assert!(err.contains("twice"), "{err}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// `KNOWN_KEYS` is maintained by hand; this is what keeps it honest. A
    /// field added to `Workflow` without a matching entry would make that key
    /// an error in every workflow file that used it — a worse failure than the
    /// silent ignoring the list exists to replace.
    #[test]
    fn every_workflow_field_is_listed_as_a_known_key() {
        // Populated rather than defaulted: nearly every field is
        // `skip_serializing_if`, so a default workflow serializes to almost
        // nothing and would assert almost nothing.
        let workflow = Workflow {
            description: Some("d".into()),
            owner: Some("o".into()),
            needs: vec!["n".into()],
            requires: vec!["r".into()],
            env_file: vec![".env".into()],
            required_env: vec!["E".into()],
            env: vec!["K".to_string()],
            tags: vec!["t".into()],
            cache: Some(Default::default()),
            steps: vec![Default::default()],
            background: vec!["b".into()],
            after: vec!["a".into()],
            wave_grouping: Some("g".into()),
        };

        let yaml = crate::format::to_string(&workflow, crate::format::Format::Yaml).unwrap();
        let serialized: std::collections::BTreeMap<String, serde_yaml_ng::Value> =
            crate::format::from_str(&yaml, crate::format::Format::Yaml).unwrap();

        for key in serialized.keys() {
            assert!(
                Workflow::KNOWN_KEYS.contains(&key.as_str()),
                "`{key}` is a Workflow field but is missing from KNOWN_KEYS, so a \
                 workflow file setting it would be rejected"
            );
        }
        for key in Workflow::KNOWN_KEYS {
            if Workflow::KEY_ALIASES.contains(key) {
                continue;
            }
            assert!(
                serialized.contains_key(*key),
                "KNOWN_KEYS lists `{key}`, which is not a Workflow field"
            );
        }
    }

    #[test]
    fn a_typoed_workflow_key_is_refused_rather_than_ignored() {
        let root = scratch("typo_key");
        let m = write_member_as(&root, "api", "ciabatta.yaml", "workspace:\n  name: api\n");
        write_workflow_as(&m, "build.yaml", "step:\n  - name: b\n    run: \"true\"\n");

        let err = Workspace::load(&root).unwrap_err().to_string();
        // The key, the line it is on, and what it was probably meant to be.
        assert!(err.contains("`step` is not a key here"), "{err}");
        assert!(err.contains("did you mean `steps`"), "{err}");
        assert!(err.contains("> 1 | step:"), "{err}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// `name:` is the most natural wrong key to write here, so it gets its own
    /// answer rather than a "did you mean" with nothing close to offer.
    #[test]
    fn a_workflow_file_setting_name_is_told_where_the_name_comes_from() {
        let root = scratch("name_key");
        let m = write_member_as(&root, "api", "ciabatta.yaml", "workspace:\n  name: api\n");
        write_workflow_as(
            &m,
            "build.yaml",
            "name: something-else\nsteps:\n  - name: b\n    run: \"true\"\n",
        );

        let err = Workspace::load(&root).unwrap_err().to_string();
        assert!(err.contains("named by its filename"), "{err}");
        assert!(err.contains("`build`"), "{err}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// A TOML workflow predates the check, and a key it has always carried
    /// must not start failing now.
    #[test]
    fn an_unknown_key_in_a_legacy_toml_workflow_is_left_alone() {
        let root = scratch("toml_key");
        let m = write_member(&root, "api", "[workspace]\nname = \"api\"\n");
        write_workflow(
            &m,
            "build",
            "step = 1\n[[steps]]\nname = \"b\"\nrun = \"true\"\n",
        );

        assert!(Workspace::load(&root).is_ok());
        std::fs::remove_dir_all(&root).ok();
    }

    /// The whole point of the diagnostic: the error names the file, quotes the
    /// line and says what was wrong with it.
    #[test]
    fn a_malformed_workflow_file_reports_the_line_it_failed_on() {
        let root = scratch("bad_yaml");
        let m = write_member_as(&root, "api", "ciabatta.yaml", "workspace:\n  name: api\n");
        write_workflow_as(
            &m,
            "build.yaml",
            "steps:\n  - name: compile\n    run: cargo build\n   - name: test\n     run: cargo test\n",
        );

        let err = format!("{:#}", Workspace::load(&root).unwrap_err());
        assert!(err.contains("build.yaml is not valid YAML"), "{err}");
        assert!(err.contains("> 4 |    - name: test"), "{err}");
        assert!(err.contains("indentation-sensitive"), "{err}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn umbrella_root_contributes_toolchain_but_is_not_a_member() {
        let root = scratch("umbrella");
        write_member(
            &root,
            ".",
            "[workspace]\numbrella = true\n\n[toolchain.protoc]\nhint = \"brew install protobuf\"\n",
        );
        write_member(&root, "api", "[workspace]\nname = \"api\"\n");

        let ws = Workspace::load(&root).unwrap();
        assert_eq!(ws.members.len(), 1);
        assert_eq!(ws.members[0].name, "api");
        assert_eq!(ws.hint("protoc"), Some("brew install protobuf"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn tool_on_path_finds_a_real_binary_and_misses_a_made_up_one() {
        // `sh` exists on every unix runner; the CI image for windows has cmd.
        let present = if cfg!(windows) { "cmd" } else { "sh" };
        assert!(tool_on_path(present));
        assert!(!tool_on_path("ciabatta-definitely-not-a-real-tool"));
        // An empty requirement is vacuously satisfied rather than always failing.
        assert!(tool_on_path("  "));
    }

    #[test]
    fn missing_tools_groups_by_tool_and_carries_the_hint() {
        let root = scratch("tools");
        write_member(
            &root,
            ".",
            "[workspace]\numbrella = true\n[toolchain.nope-not-real]\nhint = \"install nope\"\n",
        );
        write_member(&root, "api", "[workspace]\nname = \"api\"\n");
        let ws = Workspace::load(&root).unwrap();

        let steps = vec![
            RunStep {
                name: "one".into(),
                run: Some("true".into()),
                requires: vec!["nope-not-real".into()],
                ..Default::default()
            },
            RunStep {
                name: "two".into(),
                run: Some("true".into()),
                requires: vec!["nope-not-real".into()],
                ..Default::default()
            },
        ];
        let missing = missing_tools(&ws, &steps);
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].needed_by, vec!["one", "two"]);
        assert_eq!(missing[0].hint.as_deref(), Some("install nope"));

        std::fs::remove_dir_all(&root).ok();
    }
}

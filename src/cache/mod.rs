//! Build caching: skipping work whose inputs and outputs haven't moved.
//!
//! The bargain is explicit rather than clever. A workspace says what its build
//! *reads* (`inputs`) and what it *writes* (`outputs`); ciabatta hashes the
//! former into a key, and stores the latter under it. Next time, if the inputs
//! hash to the same key and the stored outputs are still byte-for-byte what
//! they were, there is nothing to do.
//!
//! Three decisions are worth stating outright, because they're the ones that
//! make a cache trustworthy rather than merely fast:
//!
//! * **Off by default.** A cache that turns itself on is a cache that will one
//!   day serve somebody a stale artifact they never asked to be cached. Opting
//!   in is one line, and it's the line where you also say what your inputs are
//!   — which is the part that actually has to be right.
//!
//! * **Outputs are verified, not assumed.** A key match says the inputs didn't
//!   change; it says nothing about whether somebody deleted `dist/` or edited a
//!   generated file by hand. So the outputs are hashed too, and a mismatch is a
//!   rebuild. This is the difference between "we think this is current" and
//!   "this is current".
//!
//! * **An undeclared input is a wrong answer, not a slow one.** If a build
//!   reads a file that isn't in `inputs`, changing that file won't change the
//!   key and the cache will confidently hand back the wrong artifact. That's
//!   why [`ciabatta dry-run`] exists, and why `cache init` scaffolds `inputs`
//!   from what's actually in the directory instead of leaving it empty.
//!
//! * **Every path is relative to the workspace root.** Not to the
//!   sub-workspace a step came from — to the root, the same place `cache.remote`
//!   is configured. One project is one cache, so one directory has to be what
//!   its paths mean; anything else needs `../` to reach a sibling, and a `../`
//!   in a stored path escapes the entry it belongs to and collides with every
//!   other entry for that target. So `tool_frontend/dist/**/*`, never `dist/**/*`
//!   written inside `tool_frontend`.
//!
//! [`ciabatta dry-run`]: crate::cache::plan

pub mod cargo;
pub mod cli;
pub mod comments;
pub mod diff;
pub mod graph;
pub mod pulls;
pub mod scope;
pub mod store;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Set (to anything truthy) in a run's environment, this ignores the cache as
/// `--force` does: every step runs, and what it produces is still stored. An
/// env file may set it, which is the point — `.ciabatta/.env.prod` saying
/// `CIABATTA_FORCE=true` makes every prod build a fresh one, whoever starts it
/// and wherever it runs.
pub const FORCE_VAR: &str = "CIABATTA_FORCE";

/// The value of [`FORCE_VAR`], when it's set to something that means "on".
pub fn forced_by(env: &std::collections::HashMap<String, String>) -> Option<String> {
    env.get(FORCE_VAR)
        .filter(|v| crate::environment::truthy(v))
        .map(|v| v.trim().to_string())
}

/// The `cache:` section of a workspace's config.
///
/// ```yaml
/// cache:
///   enabled: true
///   inputs:  ["src/**/*.rs", "Cargo.toml"]
///   outputs: ["target/release/app"]
/// ```
#[derive(Debug, Deserialize, Serialize, Clone, Default, PartialEq)]
pub struct CacheConfig {
    /// Whether caching is on. Absent or false means every build runs, which is
    /// the behaviour of every ciabatta before 0.2.0 and the one a project keeps
    /// until it says otherwise.
    ///
    /// Tri-state on purpose. Cache settings are declared at three levels —
    /// workspace, workflow, target — and a target that writes `inputs:` without
    /// mentioning `enabled` means "these are my files", not "turn caching off".
    /// A plain `bool` cannot tell that apart from an explicit `enabled: false`,
    /// which is exactly the difference [`crate::cache::graph::effective`] has to
    /// respect for per-target dependencies to be usable. Use [`Self::is_on`]
    /// rather than reading this directly.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,

    /// Glob patterns for the files a build reads, relative to the **workspace
    /// root** — not to the sub-workspace the step came from, even when the
    /// `cache:` section is written there. Changing any of them changes the key,
    /// and so forces a rebuild.
    ///
    /// A build that reads something not listed here will be handed a stale
    /// result. `ciabatta cache init` scaffolds these from the directory's real
    /// contents for exactly that reason.
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<String>,

    /// Earlier steps whose `outputs` this build reads: each one's output
    /// patterns are added to this build's inputs, so a change to what it wrote
    /// rebuilds this one — and the list never goes stale when its outputs are
    /// edited, which a copy of them would.
    ///
    /// Each entry is a step's cache id, `<member>:<workflow>:<step>`, or the
    /// shorter `<workflow>:<step>` / `<step>` when that is unambiguous in the
    /// graph. The step has to come before this one — something it `needs`,
    /// directly or through its workflow — so its outputs are written before
    /// they are read. Resolved when the graph compiles, into
    /// [`Self::upstream_outputs`].
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inputs_from: Vec<String>,

    /// What [`Self::inputs_from`] resolved to: the output patterns of the
    /// steps it names. Filled in by the workflow compiler — whatever a config
    /// writes here is replaced — and serialized only so a step handed to the
    /// daemon arrives with it.
    ///
    /// Kept apart from `inputs` for two reasons: a level declaring
    /// `inputs_from` must not replace the `inputs` it inherited, and
    /// `gitignore` doesn't apply to these — build output is usually ignored,
    /// and it is exactly what was asked for.
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub upstream_outputs: Vec<String>,

    /// Glob patterns for the files a build writes, relative to the workspace
    /// root like [`Self::inputs`]. These are what gets stored and restored on a
    /// hit, and what's verified against the manifest before a hit is granted.
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<String>,

    /// This build writes nothing a later step reads: a test, a lint, a type
    /// check, a notification.
    ///
    /// Only meaningful with no `outputs`. A step that declares neither is one
    /// the cache can't account for — it might have written anything — so it
    /// runs every time and so does every step that needs it, which is how one
    /// `lint` at the root of a graph stops everything behind it from ever being
    /// reused. Saying it writes nothing makes it accountable: with its inputs
    /// unchanged it is skipped like any other hit, and its dependents key on it
    /// normally.
    ///
    /// Tri-state for the same reason as `enabled`: a level that doesn't
    /// mention it inherits it rather than switching it off.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_outputs: Option<bool>,

    /// Extra environment variables for the key. Optional: every variable a
    /// step gets from a deprecated `workspace.env`, its workflow's `env` list and its workflow's
    /// `required_env` already keys it — see [`Self::with_step_env`]. List here
    /// only what a build reads from the ambient environment without declaring
    /// it, like a `PROFILE` set in the shell.
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<String>,

    /// Of [`Self::env`], the names whose values go into the key and the
    /// stored manifest as a digest rather than as written: a workflow's
    /// `required_env`, which is where tokens and credentials are declared.
    /// Never written in config — filled in from the workflow when a step's
    /// effective settings are worked out.
    #[serde(skip)]
    pub secret_env: Vec<String>,

    /// Glob patterns never treated as inputs even when `inputs` would match
    /// them. Build output living under a source tree is the usual case.
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,

    /// Leave out of `inputs` whatever git would ignore: every `.gitignore` in
    /// the tree, nested ones included, and `.git/info/exclude`. The user's
    /// global excludes file is deliberately not read — it differs from machine
    /// to machine, and a key that depends on whose laptop computed it can never
    /// be shared through the remote.
    ///
    /// This is what lets `inputs: ["crates/**/*"]` mean "the sources" rather
    /// than "the sources and every build artifact sitting next to them". Only
    /// inputs: outputs live in ignored directories almost by definition.
    ///
    /// Tri-state like `enabled`, so a level that doesn't mention it inherits
    /// it. Off when unset, because turning it on moves every existing key.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gitignore: Option<bool>,

    /// Key source files on their code alone: see [`comments`]. Usually set
    /// once for the whole repo, by `sha_without_comments` at the top of the
    /// root config, which is what an unset one here takes. A step that reads
    /// comments — a formatter's check, a documentation build — turns it off.
    ///
    /// Inputs only: an output is stored and restored, so its bytes count.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha_without_comments: Option<bool>,

    /// A Rust build's inputs and outputs, worked out by Cargo: see
    /// [`cargo`]. Added to whatever `inputs` and `outputs` say, never instead
    /// of them, so a build that also reads `assets/` lists just that.
    ///
    /// Replaced wholesale by a level that declares its own, like `inputs`.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cargo: Option<cargo::CargoSpec>,

    /// The step's own sub-workspace, relative to the workspace root, which is
    /// where `cargo` looks for a manifest when it names none. Never written in
    /// config — filled in by [`Self::with_home`] when a step's effective
    /// settings are worked out.
    #[serde(skip)]
    pub home: Option<String>,

    /// The step's environment, where a variable in `cargo.profile` is read
    /// before the process's own. Never written in config — filled in by
    /// [`Self::with_values`] where a step's environment is known.
    #[serde(skip)]
    pub values: BTreeMap<String, String>,

    /// The shared cache this workspace reads from and writes to, when it has
    /// one. Local-only caching needs none of this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote: Option<RemoteRef>,
}

/// How a workspace reaches the shared remote cache, and who it is there.
#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct RemoteRef {
    /// Base URL of the remote cache server (`ciabatta remote-cache start`).
    ///
    /// In the config this may also be a list of URLs to try in order:
    ///
    /// ```yaml
    /// cache:
    ///   remote:
    ///     url:
    ///       - https://cache.internal:8380
    ///       - https://cache-dr.internal:8380
    /// ```
    ///
    /// The first is the primary and the rest are read as [`Self::backups`]
    /// placed ahead of any listed there, each with the primary's
    /// `tls_verify`.
    pub url: String,

    /// The name this project is known by on the server. Defaults to the
    /// workspace's own name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,

    /// The identifier the server assigned when this project first registered.
    ///
    /// Written back into the config by `ciabatta cache init` (or on first
    /// contact) and committed alongside it, so every checkout of the repo — and
    /// every CI runner — resolves to the same project rather than registering a
    /// new one under the same name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,

    /// Read from the remote cache but never write to it. What CI wants for
    /// pull-request builds: they benefit from everyone else's artifacts without
    /// being able to poison the cache for the main branch.
    #[serde(default)]
    #[serde(skip_serializing_if = "crate::format::is_false")]
    pub read_only: bool,

    /// Verify the server's TLS certificate.
    ///
    /// Defaults to on, and should stay on for anything reachable beyond your
    /// own machine. Turn it off for a cache behind a self-signed certificate,
    /// or an internal CA you haven't installed — but know what you're buying:
    /// with verification off, HTTPS is an encrypted channel to whoever
    /// answered, so the build artifacts it hands back are only as trustworthy
    /// as the network between you.
    // Not skipped when false: this defaults to `true`, so omitting `false`
    // would silently turn verification back on.
    #[serde(default = "default_true")]
    pub tls_verify: bool,

    /// Turn the remote off without deleting its settings.
    // Not skipped when false: this defaults to `true`, so omitting `false`
    // would silently turn it back on.
    #[serde(default = "default_true")]
    pub enabled: bool,

    /// More servers holding the same cache, tried in order when this one
    /// can't be reached. A run uses one server at a time; the servers keep
    /// each other in step themselves (`peers:` in each server's config — see
    /// [`crate::remote_cache::peers`]).
    ///
    /// ```yaml
    /// cache:
    ///   remote:
    ///     url: https://cache.internal:8380
    ///     backups:
    ///       - https://cache-dr.internal:8380
    ///       - url: https://cache-eu.internal:8380
    ///         tls_verify: false
    /// ```
    ///
    /// Every server knows the project by the one `project` id above; a
    /// backup that hasn't seen it yet adopts it on first contact.
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub backups: Vec<BackupRef>,
}

impl<'de> Deserialize<'de> for RemoteRef {
    /// Field for field what a derive would do, except that `url` may be a
    /// list: its first entry is the primary, the rest become backups.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Urls {
            One(String),
            Many(Vec<String>),
        }
        #[derive(Deserialize)]
        struct Raw {
            url: Urls,
            #[serde(default)]
            name: Option<String>,
            #[serde(default)]
            project: Option<String>,
            #[serde(default)]
            read_only: bool,
            #[serde(default = "default_true")]
            tls_verify: bool,
            #[serde(default = "default_true")]
            enabled: bool,
            #[serde(default)]
            backups: Vec<BackupRef>,
        }
        let raw = Raw::deserialize(deserializer)?;
        let (url, mut backups) = match raw.url {
            Urls::One(url) => (url, Vec::new()),
            Urls::Many(urls) => {
                let mut urls = urls.into_iter();
                let first = urls.next().ok_or_else(|| {
                    serde::de::Error::custom(
                        "`cache.remote.url` is an empty list; give it at least one URL",
                    )
                })?;
                let rest = urls
                    .map(|url| BackupRef {
                        url,
                        tls_verify: raw.tls_verify,
                        read_only: false,
                    })
                    .collect();
                (first, rest)
            }
        };
        backups.extend(raw.backups);
        Ok(RemoteRef {
            url,
            name: raw.name,
            project: raw.project,
            read_only: raw.read_only,
            tls_verify: raw.tls_verify,
            enabled: raw.enabled,
            backups,
        })
    }
}

/// One of [`RemoteRef::backups`]: a URL, or a URL with its own TLS and
/// write settings. The project's name and id are the primary's.
#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct BackupRef {
    pub url: String,

    /// Verify this server's TLS certificate. See [`RemoteRef::tls_verify`].
    #[serde(default = "default_true")]
    pub tls_verify: bool,

    /// Read from this server but never write to it. On when the primary is
    /// read-only, whatever this says.
    #[serde(default)]
    #[serde(skip_serializing_if = "crate::format::is_false")]
    pub read_only: bool,
}

impl<'de> Deserialize<'de> for BackupRef {
    /// A bare string is the URL with every other setting at its default — the
    /// common case, and the one that reads naturally in a list.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Full {
            url: String,
            #[serde(default = "default_true")]
            tls_verify: bool,
            #[serde(default)]
            read_only: bool,
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Either {
            Url(String),
            Full(Full),
        }
        Ok(match Either::deserialize(deserializer)? {
            Either::Url(url) => BackupRef {
                url,
                tls_verify: true,
                read_only: false,
            },
            Either::Full(full) => BackupRef {
                url: full.url,
                tls_verify: full.tls_verify,
                read_only: full.read_only,
            },
        })
    }
}

/// One server a project's remote cache lives on: the primary, or a backup.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteServer {
    pub url: String,
    pub tls_verify: bool,
    pub read_only: bool,
    pub backup: bool,
}

impl RemoteRef {
    /// Every server this cache is on, the primary first and then the backups
    /// in the order written — the order a lookup tries them in. A backup
    /// repeating the primary's URL, or another backup's, is listed once.
    pub fn servers(&self) -> Vec<RemoteServer> {
        let mut out = vec![RemoteServer {
            url: self.url.clone(),
            tls_verify: self.tls_verify,
            read_only: self.read_only,
            backup: false,
        }];
        for backup in &self.backups {
            let url = backup.url.trim();
            let normal = crate::remote_cache::client::normalize(url);
            if url.is_empty()
                || out
                    .iter()
                    .any(|s| crate::remote_cache::client::normalize(&s.url) == normal)
            {
                continue;
            }
            out.push(RemoteServer {
                url: url.to_string(),
                tls_verify: backup.tls_verify,
                read_only: self.read_only || backup.read_only,
                backup: true,
            });
        }
        out
    }
}

impl Default for RemoteRef {
    /// Hand-written rather than derived, so `tls_verify` and `enabled` default
    /// to `true` here exactly as they do when a config is parsed. A derived
    /// `Default` would give `false` for both and quietly disagree with the file.
    fn default() -> Self {
        RemoteRef {
            url: String::new(),
            name: None,
            project: None,
            read_only: false,
            tls_verify: true,
            enabled: true,
            backups: Vec::new(),
        }
    }
}

fn default_true() -> bool {
    true
}

impl CacheConfig {
    /// The value a declared variable contributes to the key: as written, or
    /// as `sha256:<digest>` for one of [`Self::secret_env`] — so a changed
    /// token still changes the key, but the token itself never lands in a
    /// manifest that is uploaded to a shared server. Unset is empty either way.
    pub fn env_value(&self, name: &str, env: &BTreeMap<String, String>) -> String {
        let value = env.get(name).cloned().unwrap_or_default();
        if !value.is_empty() && self.secret_env.iter().any(|s| s == name) {
            format!("sha256:{}", hash_bytes(value.as_bytes()))
        } else {
            value
        }
    }

    /// Fold a step's own environment into what keys it: every variable its
    /// deprecated `workspace.env` gives it, every name in its workflow's `env`, and every name in its
    /// workflow's `required_env`. A build's result depends on the variables it
    /// was run with, so declaring them once in `env:` / `required_env` is
    /// enough — `cache.env` only needs whatever else a build reads.
    pub fn with_step_env(mut self, step: &crate::run::RunStep) -> Self {
        let mut names: BTreeSet<String> = self.env.iter().cloned().collect();
        names.extend(step.env.keys().cloned());
        names.extend(step.required_env.iter().cloned());
        names.extend(step.declared_env.iter().cloned());
        // A profile read from a variable keys on it: the same sources built
        // as debug and as release are different builds.
        names.extend(self.cargo.as_ref().and_then(|c| c.profile_var()));
        // And so does what Cargo reads from the environment to decide how to
        // compile: flags change the code generated, and a target changes
        // which platform it's for.
        if self.cargo.is_some() {
            names.extend(cargo::CARGO_ENV.iter().map(|n| n.to_string()));
        }
        self.env = names.into_iter().collect();
        // A workflow's `env` names its values rather than writing them, so they
        // come from a `.env` — and one whose name says it's a credential is
        // keyed by digest, the same as a `required_env` token.
        for name in &step.declared_env {
            if crate::run::envdeps::looks_secret(name)
                && !step.env.contains_key(name)
                && !self.secret_env.contains(name)
            {
                self.secret_env.push(name.clone());
            }
        }
        for name in &step.required_env {
            // A value the file itself writes down is no secret.
            if !step.env.contains_key(name) && !self.secret_env.contains(name) {
                self.secret_env.push(name.clone());
            }
        }
        self
    }

    /// Whether caching was asked for. An unset `enabled` is off, the same as
    /// `false` — the difference between the two only matters when one level's
    /// settings are layered over another's.
    pub fn is_on(&self) -> bool {
        self.enabled.unwrap_or(false)
    }

    /// Why this config isn't caching, in one line, or `None` when it is.
    ///
    /// Enabled but with no `inputs` counts as off: with nothing to hash, every
    /// build would key the same and the first result would be served forever.
    /// Treating that as "off" is safer than treating it as "always hit".
    pub fn why_disabled(&self) -> Option<&'static str> {
        if !self.is_on() {
            Some("caching is off (set `cache.enabled: true` to turn it on)")
        } else if self.inputs.is_empty()
            && self.inputs_from.is_empty()
            && self.upstream_outputs.is_empty()
            && self.cargo.is_none()
        {
            Some("no `cache.inputs` are declared, so there's nothing to key on")
        } else {
            None
        }
    }

    /// Whether the shared cache should be consulted for this workspace.
    pub fn remote(&self) -> Option<&RemoteRef> {
        self.remote
            .as_ref()
            .filter(|r| r.enabled && !r.url.trim().is_empty())
    }

    /// Hash the files this build reads.
    ///
    /// `exclude` applies here and only here. It exists so a build output
    /// directory sitting under a source tree doesn't count as an input — and
    /// since `cache init` proposes exactly that (`outputs: dist/**/*`,
    /// `exclude: dist`), applying it to outputs as well would erase them and
    /// quietly turn caching off. Hence two named methods rather than one
    /// function with a flag.
    /// Another sub-workspace's files are never this build's inputs: see
    /// [`nested_workspaces_except`]. `own` is the step's own sub-workspace,
    /// relative to `dir` — the one member whose files it is precisely the
    /// point of this build to read. `None` for a step belonging to the root.
    pub fn hash_inputs(&self, dir: &Path, own: Option<&str>) -> Result<Vec<FileHash>> {
        let read = match self.sha_without_comments.unwrap_or(false) {
            true => Read::Code,
            false => Read::Bytes,
        };
        self.inputs_matching(dir, own, read)
    }

    /// The files this build reads, listed but not hashed — see
    /// [`list_matching`].
    pub fn list_inputs(&self, dir: &Path, own: Option<&str>) -> Result<Vec<FileHash>> {
        self.inputs_matching(dir, own, Read::Nothing)
    }

    /// Record which sub-workspace this config's step belongs to — `None` or
    /// `"."` for the root — so `cargo` can find that step's manifest.
    pub fn with_home(mut self, home: Option<String>) -> Self {
        self.home = home.filter(|h| !h.is_empty() && h != ".");
        self
    }

    /// Record the step's environment, so a variable `cargo.profile` names is
    /// read from the same values the step runs with and keys on.
    pub fn with_values(mut self, values: &BTreeMap<String, String>) -> Self {
        self.values = values.clone();
        self
    }

    /// What [`Self::cargo`] resolves to, when it is set.
    pub fn cargo_resolved(&self, dir: &Path) -> Result<Option<cargo::Resolved>> {
        self.cargo
            .as_ref()
            .map(|spec| {
                // A step asks for its closure several times over while it is
                // planned — for its inputs, its outputs, its warnings.
                let key = format!(
                    "{}\0{:?}\0{spec:?}\0{:?}",
                    dir.display(),
                    self.home,
                    self.values
                );
                scope::resolved(key, || {
                    cargo::resolve_with(dir, self.home.as_deref(), spec, &self.values)
                })
            })
            .transpose()
    }

    fn inputs_matching(&self, dir: &Path, own: Option<&str>, read: Read) -> Result<Vec<FileHash>> {
        let kept = self.kept_by_gitignore(dir)?;
        let mut files = matching(
            dir,
            &self.inputs,
            &self.input_exclude(dir, own),
            kept.as_deref(),
            read,
        )?;
        // An upstream step's outputs, unfiltered by `gitignore` and by the
        // sibling-workspace exclusion: they are usually build output, often in
        // another sub-workspace, and naming the step is asking for them.
        if !self.upstream_outputs.is_empty() {
            let exclude = self.exclude.clone();
            let mut merged: BTreeMap<String, FileHash> =
                files.drain(..).map(|f| (f.path.clone(), f)).collect();
            // Its bytes, comments and all: what a step wrote may be about to
            // be packaged or served, not compiled.
            let read = match read {
                Read::Code => Read::Bytes,
                read => read,
            };
            for file in matching(dir, &self.upstream_outputs, &exclude, None, read)? {
                merged.entry(file.path.clone()).or_insert(file);
            }
            files = merged.into_values().collect();
        }

        let Some(resolved) = self.cargo_resolved(dir)? else {
            return Ok(files);
        };
        // Cargo's half has its own exclusions. A sibling sub-workspace is
        // still somebody else's entry — unless a crate in it is a path
        // dependency, in which case its sources are compiled into this build's
        // artifact and leaving them out of the key is the stale-hit bug this
        // whole section exists to prevent. And `.gitignore` always applies:
        // a package directory walked whole would otherwise sweep up its own
        // `target/`.
        let mut exclude = self.exclude.clone();
        exclude.extend(resolved.exclude.iter().cloned());
        exclude.extend(nested_workspaces_through(dir, |rel| {
            Some(rel) == own || resolved.reaches_into(rel)
        }));
        let kept = match kept {
            Some(kept) => kept,
            None => not_ignored(dir)?,
        };
        let from_cargo = matching(dir, &resolved.inputs, &exclude, Some(&kept), read)?;

        let mut merged: BTreeMap<String, FileHash> =
            files.drain(..).map(|f| (f.path.clone(), f)).collect();
        for file in from_cargo {
            merged.entry(file.path.clone()).or_insert(file);
        }
        Ok(merged.into_values().collect())
    }

    /// Every output pattern: what `outputs` says, and the artifacts `cargo`
    /// resolves to.
    fn output_patterns(&self, dir: &Path) -> Result<Vec<String>> {
        let mut patterns = self.outputs.clone();
        if let Some(resolved) = self.cargo_resolved(dir)? {
            patterns.extend(resolved.outputs);
        }
        Ok(patterns)
    }

    /// Files rustc reports reading for this build's `cargo` artifacts that its
    /// inputs don't cover — each one a change that would not invalidate its
    /// cache entry. Empty without `cargo`, and before a first build.
    ///
    /// `upstream` is what the steps this one needs produced: a build reading
    /// those is keyed on them already, through their output fingerprints.
    pub fn undeclared_reads(
        &self,
        dir: &Path,
        own: Option<&str>,
        upstream: &HashSet<String>,
    ) -> Result<Vec<String>> {
        let Some(resolved) = self.cargo_resolved(dir)? else {
            return Ok(Vec::new());
        };
        let reads = cargo::dep_info_reads(dir, &resolved);
        if reads.is_empty() {
            return Ok(Vec::new());
        }
        let covered: HashSet<String> = self
            .list_inputs(dir, own)?
            .into_iter()
            .map(|f| f.path)
            .collect();
        Ok(reads
            .into_iter()
            .filter(|r| !covered.contains(r) && !upstream.contains(r))
            .collect())
    }

    /// Variables this build's build scripts asked to be rerun on
    /// (`rerun-if-env-changed`) that don't key it. Empty without `cargo`, and
    /// before a first build.
    pub fn undeclared_build_env(&self, dir: &Path) -> Result<Vec<String>> {
        let Some(resolved) = self.cargo_resolved(dir)? else {
            return Ok(Vec::new());
        };
        Ok(cargo::build_script_env(dir, &resolved)
            .into_iter()
            .filter(|name| !self.env.contains(name))
            .collect())
    }

    /// Whether `cargo` will supply outputs, without running Cargo to find out.
    fn cargo_declares_outputs(&self) -> bool {
        self.cargo.as_ref().is_some_and(|c| !c.artifacts.is_empty())
    }

    /// With `gitignore: true`, every path under `dir` git would keep; `None`
    /// when the setting is off and nothing is filtered.
    fn kept_by_gitignore(&self, dir: &Path) -> Result<Option<Arc<HashSet<String>>>> {
        if self.gitignore.unwrap_or(false) {
            not_ignored(dir).map(Some)
        } else {
            Ok(None)
        }
    }

    /// What is kept out of this build's inputs: what it declared, plus every
    /// sub-workspace that owns its own cache entry.
    ///
    /// And every output pattern: **an output is never an input.** A file the
    /// build writes that is also hashed into its key can never hit — the first
    /// run keys on a tree without it, the build writes it, and the next run's
    /// key includes it. Matched on the patterns rather than on the files that
    /// exist, so the input set is the same before the first build as after it.
    /// What this drops is reported by [`Self::outputs_in_inputs`], so the
    /// config can be fixed rather than quietly corrected forever.
    pub fn input_exclude(&self, dir: &Path, own: Option<&str>) -> Vec<String> {
        let mut exclude = self.exclude.clone();
        exclude.extend(nested_workspaces_except(dir, own));
        exclude.extend(self.outputs.iter().cloned());
        exclude
    }

    /// The files `inputs` would match that an output pattern also covers, and
    /// so are treated as outputs only — sorted, for a warning to name.
    pub fn outputs_in_inputs(&self, dir: &Path, own: Option<&str>) -> Result<Vec<String>> {
        if self.inputs.is_empty() || self.outputs.is_empty() {
            return Ok(Vec::new());
        }
        let mut exclude = self.exclude.clone();
        exclude.extend(nested_workspaces_except(dir, own));
        let outputs = Excluder::new(dir, &self.outputs);
        Ok(list_matching(dir, &self.inputs, &exclude)?
            .into_iter()
            .map(|f| f.path)
            .filter(|path| outputs.matches(path))
            .collect())
    }

    /// Whether the input `glob`, on its own, comes to any file once what is
    /// kept out of the inputs is.
    pub fn contributes(&self, glob: &str, dir: &Path, own: Option<&str>) -> bool {
        let Ok(kept) = self.kept_by_gitignore(dir) else {
            return false;
        };
        let exclude = self.input_exclude(dir, own);
        matching(
            dir,
            &[glob.to_string()],
            &exclude,
            kept.as_deref(),
            Read::Nothing,
        )
        .is_ok_and(|files| !files.is_empty())
    }

    /// The files this build writes, listed but not hashed.
    pub fn list_outputs(&self, dir: &Path) -> Result<Vec<FileHash>> {
        list_matching(dir, &self.output_patterns(dir)?, &[])
    }

    /// Whether a run of this build can be shown to have produced what it did.
    ///
    /// A step that declares outputs is accountable for them: they're hashed
    /// after it runs, so its dependents' keys move exactly when its result
    /// moved, and only then. A step that declares none fingerprints to the same
    /// (empty) value whatever it just did, so nothing downstream can tell a
    /// rerun that changed everything from one that changed nothing — which is
    /// why a step behind one of those has to run too. See
    /// [`Reason::UpstreamReran`].
    pub fn accounts_for_its_outputs(&self) -> bool {
        !self.outputs.is_empty() || self.cargo_declares_outputs() || self.writes_nothing()
    }

    /// Whether this build declared that it writes nothing anyone reads
    /// (`no_outputs: true`, with no `outputs` to contradict it).
    pub fn writes_nothing(&self) -> bool {
        self.outputs.is_empty()
            && !self.cargo_declares_outputs()
            && self.no_outputs.unwrap_or(false)
    }

    /// Hash the files this build writes. Never filtered by `exclude`.
    ///
    /// Nor by [`nested_workspaces`]: a step that legitimately writes into a
    /// sub-workspace's tree (a generator putting stubs where the package that
    /// consumes them lives) has to be able to record what it produced, and
    /// unlike an undeclared input an over-broad output can only ever cost a
    /// rebuild.
    pub fn hash_outputs(&self, dir: &Path) -> Result<Vec<FileHash>> {
        hash_matching(dir, &self.output_patterns(dir)?, &[])
    }
}

/// What each step of a graph produced, and what it needs — so a file a build
/// read can be told apart as one an upstream step made (keyed already,
/// through `needs`) or one it should have declared.
#[derive(Debug, Default, Clone)]
pub struct Produced {
    steps: std::collections::HashMap<String, (Vec<String>, Vec<String>)>,
}

impl Produced {
    pub fn record(&mut self, name: &str, needs: &[String], outputs: &[FileHash]) {
        self.steps.insert(
            name.to_string(),
            (
                needs.to_vec(),
                outputs.iter().map(|f| f.path.clone()).collect(),
            ),
        );
    }

    /// Every output of the steps in `needs`, and of the steps they need, all
    /// the way up.
    pub fn upstream_of(&self, needs: &[String]) -> HashSet<String> {
        let mut out = HashSet::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut queue: Vec<&str> = needs.iter().map(String::as_str).collect();
        while let Some(name) = queue.pop() {
            if !seen.insert(name) {
                continue;
            }
            if let Some((needs, outputs)) = self.steps.get(name) {
                out.extend(outputs.iter().cloned());
                queue.extend(needs.iter().map(String::as_str));
            }
        }
        out
    }
}

/// Sub-workspaces nested under `dir`, as paths relative to it.
///
/// A monorepo root's `inputs` are written as globs like `packages/**/*`, and
/// those globs cannot help but sweep up every member package underneath. That
/// is the wrong answer twice over: the root's key changes whenever any package
/// changes (so the root never hits), and the package's own key already covers
/// those files (so the work is duplicated). Each member owns its own cache
/// entry; the super-workspace's job is the files nobody else claimed.
///
/// So any directory below `dir` that opted in with its own `.ciabatta/` is
/// excluded from `dir`'s inputs automatically, and — because the scan stops at
/// the first one it finds down each branch — a sub-sub-workspace is excluded by
/// its own parent rather than counted twice.
///
/// A member can still opt back in by naming files under it explicitly: exclude
/// patterns are matched against the relative path, so `inputs` reaching into a
/// nested workspace loses only what that workspace already owns.
///
/// `own` is the exception: the member whose build this is. Every path is
/// relative to the workspace root, so a member's own step names its own files
/// through the root — `tool_frontend:build` declares
/// `tool_frontend/src/**/*`. Excluding every member from every step would
/// therefore exclude that step's entire reason for existing, leaving it keyed
/// on nothing and hitting forever — the exact failure this auto-exclusion was
/// written to prevent, aimed at the wrong target. So `own` is kept in, and the
/// scan descends *through* it to exclude what is nested below it. Everybody
/// else's subtree is still somebody else's entry.
pub fn nested_workspaces_except(dir: &Path, own: Option<&str>) -> Vec<String> {
    nested_workspaces_through(dir, |rel| Some(rel) == own)
}

/// [`nested_workspaces_except`], descending through every sub-workspace
/// `through` says yes to rather than only the step's own — the ones a
/// `cache.cargo` closure has to reach into.
pub fn nested_workspaces_through(dir: &Path, through: impl Fn(&str) -> bool) -> Vec<String> {
    let all = scope::members(dir.to_path_buf(), || {
        let _timing = crate::diagnostics::detail("look for sub-workspaces");
        let mut all = Vec::new();
        collect_members(dir, dir, 0, &mut all);
        all
    });
    // A member is somebody else's when `through` says no to it and yes to
    // every member it sits inside: below one that is somebody else's, it
    // belongs to that one, and is excluded along with it.
    let mut found: Vec<String> = Vec::new();
    for member in &all {
        let inside_through = all
            .iter()
            .filter(|outer| member.starts_with(&format!("{outer}/")))
            .all(|outer| through(outer));
        if inside_through && !through(member) {
            found.push(member.clone());
        }
    }
    found
}

/// How deep to look for nested sub-workspaces. Matches the workspace scanner's
/// own limit, so the two agree about what counts as a member.
const MAX_NEST_DEPTH: usize = 6;

/// Every sub-workspace under `root`, at any depth up to [`MAX_NEST_DEPTH`],
/// parents before what is nested in them. The same for every step, so it is
/// scanned once per plan; which of them a step excludes is worked out from it.
fn collect_members(root: &Path, dir: &Path, depth: usize, found: &mut Vec<String>) {
    if depth >= MAX_NEST_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        // A dot-directory is never a member, and descending into build output
        // and dependency trees is thousands of directories for no answer.
        if name.starts_with('.') || SKIP_SCAN_DIRS.contains(&name.as_ref()) {
            continue;
        }
        if path.join(crate::config::CIABATTA_DIR).is_dir()
            && let Ok(rel) = path.strip_prefix(root)
        {
            found.push(rel.to_string_lossy().replace('\\', "/"));
        }
        collect_members(root, &path, depth + 1, found);
    }
}

/// Directories never worth descending into when looking for nested members.
const SKIP_SCAN_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "vendor",
    "venv",
    "__pycache__",
    "coverage",
    "tmp",
];

// ─── Hashing ────────────────────────────────────────────────────────────────

/// One file's contribution to a key or a manifest: where it is and what's in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHash {
    /// Path relative to the workspace root, with `/` separators so a key
    /// computed on Windows matches one computed on Linux. Never begins `../`:
    /// the matcher refuses a pattern that reaches outside the root, because
    /// such a path escapes the artifact directory it is stored under.
    pub path: String,
    /// Hex SHA-256 of the file's contents — or, for an input keyed under
    /// `sha_without_comments`, of what is left of them.
    ///
    /// Empty for a file that was *listed* rather than hashed — see
    /// [`list_matching`], which is what `ciabatta why --all` and the run summary
    /// use. Omitted from JSON when empty so a consumer sees a missing field
    /// rather than a blank hash it might mistake for a real one. Never empty in
    /// a stored manifest or a cache key, where it is the whole point.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sha256: String,
    /// Size in bytes of what was hashed. Part of the key, being serialized
    /// with it.
    pub size: u64,
}

/// The SHA-256 of a file's contents, hex encoded.
pub fn hash_file(path: &Path) -> Result<String> {
    scope::hash(path.to_path_buf(), || hash_file_now(path))
}

fn hash_file_now(path: &Path) -> Result<String> {
    let _timing = crate::diagnostics::detail("hash files");
    let mut file =
        std::fs::File::open(path).with_context(|| format!("Failed to read {}", path.display()))?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher)
        .with_context(|| format!("Failed to read {}", path.display()))?;
    Ok(hex(&hasher.finalize()))
}

/// The SHA-256 and size of a source file without its comments and blank lines
/// — of the file as it is, when it isn't one [`comments`] can read.
fn hash_code(path: &Path) -> Result<(String, u64)> {
    if !comments::supports(path) {
        let size = path.metadata().map(|m| m.len()).unwrap_or(0);
        return Ok((hash_file(path)?, size));
    }
    scope::hash_code(path.to_path_buf(), || {
        let _timing = crate::diagnostics::detail("hash files without their comments");
        let bytes =
            std::fs::read(path).with_context(|| format!("Failed to read {}", path.display()))?;
        let stripped = comments::strip(path, &bytes).map(String::into_bytes);
        let hashed = stripped.unwrap_or(bytes);
        Ok((hash_bytes(&hashed), hashed.len() as u64))
    })
}

/// The SHA-256 of a byte string, hex encoded.
pub fn hash_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex(&hasher.finalize())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What a walk does with each file it matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Read {
    /// List it, without opening it.
    Nothing,
    /// Hash its contents.
    Bytes,
    /// Hash its code: see [`comments`].
    Code,
}

/// Expand `patterns` against `dir` into the matching files, hashed and sorted
/// by path.
///
/// Sorted because the key must not depend on the order the filesystem happened
/// to hand directory entries back in — the same tree on two machines has to
/// produce the same key or the cache is worthless.
///
/// A pattern that resolves to a **directory** means everything under it, at
/// any depth. `inputs: [src]`, `inputs: [src/]` and `inputs: ["src/**/*"]` are
/// the same declaration, and `assets/**` — which globs to the directories under
/// `assets/` rather than to their files — collects the files inside them
/// instead of quietly collecting nothing. Getting this wrong is the expensive
/// kind of wrong: a pattern that silently matches no files leaves a build
/// keyed on an empty input set, which hits forever.
///
/// Anything matching `exclude` is skipped, directories included — excluding a
/// directory excludes the tree below it. A pattern that matches nothing is not
/// an error: `outputs` legitimately match nothing before the first build, and
/// an `inputs` pattern for an optional file is a normal thing to write.
pub fn hash_matching(dir: &Path, patterns: &[String], exclude: &[String]) -> Result<Vec<FileHash>> {
    matching(dir, patterns, exclude, None, Read::Bytes)
}

/// The same expansion as [`hash_matching`], without reading a single byte.
///
/// For the times somebody wants to know *what* a target depends on rather than
/// what it currently hashes to — the run summary and the web viewer both list
/// every input of every step, and hashing a monorepo's worth of sources to
/// print a count would make simply looking at the graph as expensive as
/// building it. The `sha256` of each returned file is empty.
pub fn list_matching(dir: &Path, patterns: &[String], exclude: &[String]) -> Result<Vec<FileHash>> {
    matching(dir, patterns, exclude, None, Read::Nothing)
}

/// Every file and directory under `dir` that git would not ignore, as
/// `/`-separated paths relative to it.
///
/// Walked once up front rather than asked per path, because ignore rules are
/// inherited down the tree — whether `a/b/c` is ignored depends on every
/// `.gitignore` between it and `dir` — and the walk already prunes an ignored
/// `target/` or `node_modules/` without descending into it. Dot-files are kept
/// (`.cargo/config.toml` is an input like any other); `.git` itself never is.
///
/// Works outside a git checkout too: a `.gitignore` says what's derived
/// whether or not anyone has run `git init`, and a CI job building from a
/// source tarball should get the same key as one building from a clone.
pub fn not_ignored(dir: &Path) -> Result<Arc<HashSet<String>>> {
    scope::not_ignored(dir.to_path_buf(), || not_ignored_now(dir).map(Arc::new))
}

fn not_ignored_now(dir: &Path) -> Result<HashSet<String>> {
    let _timing = crate::diagnostics::detail("walk for what git ignores");
    let kept = std::sync::Mutex::new(HashSet::new());
    let failed = std::sync::Mutex::new(None);
    // On several threads, which pays off as soon as a checkout holds more than
    // a handful of directories. The answer is a set, so their order is moot.
    ignore::WalkBuilder::new(dir)
        .hidden(false)
        .parents(false)
        .ignore(false)
        .git_global(false)
        .git_ignore(true)
        .git_exclude(true)
        .require_git(false)
        .filter_entry(|entry| entry.file_name() != ".git" && !is_state_dir(entry.path()))
        .threads(std::thread::available_parallelism().map_or(1, |n| n.get().min(8)))
        .build_parallel()
        .run(|| {
            let mut found = Found {
                paths: Vec::new(),
                into: &kept,
            };
            let failed = &failed;
            Box::new(move |entry| {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(e) => {
                        failed.lock().unwrap().get_or_insert(e);
                        return ignore::WalkState::Quit;
                    }
                };
                if let Ok(rel) = entry.path().strip_prefix(dir) {
                    let rel = rel.to_string_lossy().replace('\\', "/");
                    if !rel.is_empty() {
                        found.paths.push(rel);
                    }
                }
                ignore::WalkState::Continue
            })
        });
    if let Some(e) = failed.into_inner().unwrap() {
        return Err(e).with_context(|| format!("Failed to walk {}", dir.display()));
    }
    Ok(kept.into_inner().unwrap())
}

/// What one thread of [`not_ignored_now`] has found, handed over when it ends
/// so the threads don't queue for the lock at every file.
struct Found<'a> {
    paths: Vec<String>,
    into: &'a std::sync::Mutex<HashSet<String>>,
}

impl Drop for Found<'_> {
    fn drop(&mut self) {
        if let Ok(mut into) = self.into.lock() {
            into.extend(self.paths.drain(..));
        }
    }
}

/// Every path under `dir`, ignored or not, each with whether it is a
/// directory — what the web app's file picker browses. `.git` is left out;
/// nothing else is.
pub fn every_path(dir: &Path) -> Result<Vec<(String, bool)>> {
    let mut all = Vec::new();
    let walk = ignore::WalkBuilder::new(dir)
        .standard_filters(false)
        .filter_entry(|entry| entry.file_name() != ".git" && !is_state_dir(entry.path()))
        .build();
    for entry in walk {
        let entry = entry.with_context(|| format!("Failed to walk {}", dir.display()))?;
        let Ok(rel) = entry.path().strip_prefix(dir) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if !rel.is_empty() {
            let is_dir = entry.file_type().is_some_and(|t| t.is_dir());
            all.push((rel, is_dir));
        }
    }
    Ok(all)
}

/// Where ciabatta keeps its own state inside a project — the local cache
/// store, run history — under any sub-workspace's `.ciabatta/`.
const STATE_DIRS: &[&str] = &["cache", "history", ".cache"];

/// Whether `path` is one of [`STATE_DIRS`]: never an input, and never worth
/// walking. A project that doesn't list them in `.gitignore` would otherwise
/// have every step walk the store — tens of thousands of files after a few
/// hundred builds, and more with each one — and a step reading the whole
/// tree would key on its own cache, and never hit.
fn is_state_dir(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| STATE_DIRS.contains(&name))
        && path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|parent| parent == crate::config::CIABATTA_DIR)
}

/// Rewrite a `**` glued to other text into the spelling the matcher accepts.
///
/// `**.json`, `src/**.rs` and `assets/img**` are how most tools let you write
/// "at any depth", but the `glob` crate only treats `**` as recursive when it
/// is a whole path component, and refuses anything else as an invalid pattern.
/// So `**.json` becomes `**/*.json` — every `.json` file at any depth — and a
/// component like `img**` becomes `img*/**`: whatever starts with `img`, and
/// everything below it. A pattern already written the strict way is returned
/// untouched.
pub fn normalize_glob(pattern: &str) -> String {
    if !pattern.contains("**") {
        return pattern.to_string();
    }
    let parts: Vec<String> = pattern
        .split('/')
        .map(|component| {
            if component == "**" || !component.contains("**") {
                return component.to_string();
            }
            // A run of stars longer than two means the same as two.
            let mut squeezed = component.to_string();
            while squeezed.contains("***") {
                squeezed = squeezed.replace("***", "**");
            }
            let pieces: Vec<&str> = squeezed.split("**").collect();
            let mut out: Vec<String> = Vec::new();
            for (i, piece) in pieces.iter().enumerate() {
                let first = i == 0;
                let last = i == pieces.len() - 1;
                match (piece.is_empty(), first, last) {
                    (true, _, _) => {}
                    // Text before the first `**`: the start of a name.
                    (false, true, _) => out.push(format!("{piece}*")),
                    // Text after the last `**`: the end of a name.
                    (false, _, true) => out.push(format!("*{piece}")),
                    (false, _, _) => out.push(format!("*{piece}*")),
                }
                if !last {
                    out.push("**".to_string());
                }
            }
            out.dedup_by(|a, b| a == "**" && b == "**");
            out.join("/")
        })
        .collect();
    parts.join("/")
}

/// `kept`, when given, is [`not_ignored`]'s answer: anything outside it is
/// skipped exactly as if it were excluded.
fn matching(
    dir: &Path,
    patterns: &[String],
    exclude: &[String],
    kept: Option<&HashSet<String>>,
    read: Read,
) -> Result<Vec<FileHash>> {
    let filter = Filter {
        rules: vec![(Policy::Exclude, Excluder::new(dir, exclude))],
        kept,
    };
    let mut seen: BTreeMap<String, FileHash> = BTreeMap::new();
    walk(dir, patterns, &filter, read, &mut seen, None)?;
    Ok(seen.into_values().collect())
}

/// Expand `patterns` under `dir` into `seen`, leaving out what `filter` does —
/// and, when `skipped` is given, recording each path left out and why.
fn walk(
    dir: &Path,
    patterns: &[String],
    filter: &Filter<'_>,
    read: Read,
    seen: &mut BTreeMap<String, FileHash>,
    mut skipped: Option<&mut BTreeMap<String, ExcludedInput>>,
) -> Result<()> {
    let _timing = crate::diagnostics::detail(match read {
        Read::Nothing => "match input and output patterns, listing what they match",
        _ => "match input and output patterns, hashing what they match",
    });
    for pattern in patterns {
        let normalized = normalize_glob(pattern);
        // `glob` has no notion of a trailing slash; strip it so `src/` reaches
        // the directory itself and is then walked like any other. A leading
        // `./` goes too, or it would survive into every relative path the walk
        // produces and no stored manifest would ever match.
        let trimmed = normalized
            .trim_end_matches(['/', '\\'])
            .trim_start_matches("./")
            .trim_start_matches(".\\");
        // A trailing `/**` means "everything under here" to anyone who writes
        // it, but `glob` yields nothing for it — so `schemas/**` silently
        // keyed on no files, and an edit under `schemas/` was served from the
        // cache. Walking the directory is what it means.
        let trimmed = match trimmed {
            "**" => "",
            other => other.strip_suffix("/**").unwrap_or(other),
        };
        // `.` — the whole workspace — is a pattern people write and glob does
        // not resolve to anything useful.
        let joined = match trimmed {
            "" | "." => dir.to_path_buf(),
            trimmed => dir.join(trimmed),
        };
        let Some(pattern_str) = joined.to_str() else {
            continue;
        };
        if let Some((base, tail)) = split_recursive(pattern_str) {
            let tail =
                Tail::new(tail).with_context(|| format!("Invalid cache pattern '{pattern}'"))?;
            let bases =
                glob::glob(base).with_context(|| format!("Invalid cache pattern '{pattern}'"))?;
            for base in bases.flatten().filter(|base| base.is_dir()) {
                descend(
                    dir,
                    &base,
                    &tail,
                    filter,
                    read,
                    seen,
                    skipped.as_deref_mut(),
                )?;
            }
            continue;
        }
        let entries = glob::glob(pattern_str)
            .with_context(|| format!("Invalid cache pattern '{pattern}'"))?;

        for entry in entries.flatten() {
            collect_into(dir, &entry, filter, read, seen, skipped.as_deref_mut())?;
        }
    }
    Ok(())
}

/// `base/**/tail`, taken apart — or `None` for a pattern with no `**`, or with
/// a second one, which [`descend`] doesn't handle and `glob` expands whole.
fn split_recursive(pattern: &str) -> Option<(&str, &str)> {
    let (base, tail) = pattern.split_once("/**/")?;
    let again = tail.split('/').any(|component| component == "**");
    (!base.is_empty() && !tail.is_empty() && !again).then_some((base, tail))
}

/// What follows the `**` in a pattern, matched at every directory below it.
enum Tail {
    /// One component, matched against each name in the directory.
    Name(glob::Pattern),
    /// Several, expanded from the directory by `glob`.
    Path(String),
}

impl Tail {
    fn new(tail: &str) -> Result<Self> {
        Ok(if tail.contains('/') {
            glob::Pattern::new(tail)?;
            Tail::Path(tail.to_string())
        } else {
            Tail::Name(glob::Pattern::new(tail)?)
        })
    }

    /// `*`: whatever is in a directory matches, at every depth.
    fn is_everything(&self) -> bool {
        matches!(self, Tail::Name(name) if name.as_str() == "*")
    }
}

fn leaves_out(dir: &Path, path: &Path, filter: &Filter<'_>) -> bool {
    path.strip_prefix(dir).is_ok_and(|rel| {
        let rel = rel.to_string_lossy().replace('\\', "/");
        filter.left_out(&rel).is_some()
    })
}

/// Collect what `tail` matches in `at` and in every directory below it.
///
/// `glob` would expand the `**` first and leave the filtering for later, which
/// reads all of `node_modules/` and `target/` to throw every path in them
/// away: seconds, in a checkout where the files worth hashing take
/// milliseconds. This never enters a directory [`Filter::prunes`].
fn descend(
    dir: &Path,
    at: &Path,
    tail: &Tail,
    filter: &Filter<'_>,
    read: Read,
    seen: &mut BTreeMap<String, FileHash>,
    mut skipped: Option<&mut BTreeMap<String, ExcludedInput>>,
) -> Result<()> {
    if is_state_dir(at) {
        return Ok(());
    }
    if let Ok(rel) = at.strip_prefix(dir) {
        let rel = rel.to_string_lossy().replace('\\', "/");
        if !rel.is_empty() && filter.prunes(&rel) {
            // Records it as left out, and goes no further.
            return collect_into(dir, at, filter, read, seen, skipped);
        }
    }
    if let Tail::Path(tail) = tail
        && let Some(at) = at.to_str()
    {
        let pattern = format!("{}/{tail}", glob::Pattern::escape(at));
        for entry in glob::glob(&pattern)?.flatten() {
            collect_into(dir, &entry, filter, read, seen, skipped.as_deref_mut())?;
        }
    }
    let entries = match std::fs::read_dir(at) {
        Ok(entries) => entries,
        // `glob` passes over what it can't read. A pattern asking for
        // everything has to say so instead: the key would be missing files.
        Err(_) if !tail.is_everything() => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("Failed to read {}", at.display())),
    };
    let mut children: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    children.sort();
    for child in children {
        let is_dir = child.is_dir();
        if let Tail::Name(pattern) = tail
            && let Some(name) = child.file_name().and_then(|name| name.to_str())
            && pattern.matches(name)
            // With `*`, what is in a matched directory is matched in its own
            // right below, so walking it from here too would only repeat it.
            // One that is left out still goes, to be reported as such.
            && !(is_dir && tail.is_everything() && !leaves_out(dir, &child, filter))
        {
            collect_into(dir, &child, filter, read, seen, skipped.as_deref_mut())?;
        }
        if is_dir {
            descend(
                dir,
                &child,
                tail,
                filter,
                read,
                seen,
                skipped.as_deref_mut(),
            )?;
        }
    }
    Ok(())
}

/// What a walk leaves out: each rule in order, then — when given — whatever
/// git would ignore. The order is the order a path is reported against, so
/// a file both excluded and git-ignored is named for the rule written in the
/// config.
struct Filter<'a> {
    rules: Vec<(Policy, Excluder)>,
    kept: Option<&'a HashSet<String>>,
}

impl Filter<'_> {
    /// Why `rel` is left out — the policy and the rule — or `None` when it
    /// isn't.
    fn left_out(&self, rel: &str) -> Option<(Policy, String)> {
        for (policy, excluder) in &self.rules {
            if let Some(rule) = excluder.matched(rel) {
                return Some((*policy, rule.to_string()));
            }
        }
        if self.kept.is_some_and(|kept| !kept.contains(rel)) {
            return Some((Policy::Gitignore, String::new()));
        }
        None
    }
}

impl Filter<'_> {
    /// Whether everything under the directory `rel` is certain to be left out,
    /// so that there is no need to look. Narrower than [`Self::left_out`]: a
    /// glob like `**/dist` leaves out the directory, but not a file in it that
    /// a pattern matches by name.
    fn prunes(&self, rel: &str) -> bool {
        self.rules.iter().any(|(_, excluder)| excluder.covers(rel))
            || self.kept.is_some_and(|kept| !kept.contains(rel))
    }
}

/// Hash `path` into `seen` — or, when it is a directory, everything beneath it.
fn collect_into(
    dir: &Path,
    path: &Path,
    filter: &Filter<'_>,
    read: Read,
    seen: &mut BTreeMap<String, FileHash>,
    mut skipped: Option<&mut BTreeMap<String, ExcludedInput>>,
) -> Result<()> {
    let Ok(rel) = path.strip_prefix(dir) else {
        return Ok(());
    };
    // An empty `rel` is `dir` itself — what `inputs: [.]` resolves to. It is a
    // directory to walk, never a file to hash.
    let rel = rel.to_string_lossy().replace('\\', "/");
    // `strip_prefix` is lexical, so `dir/../sibling` strips to `../sibling`
    // rather than failing. Such a path is stored in the manifest and then
    // joined onto the entry's artifact directory, where it escapes into a
    // location every other key for the same target also writes to — one entry
    // silently overwriting another's outputs. The remote refuses it outright.
    // Nothing needs it now that paths are relative to the workspace root.
    if rel.starts_with("../") || rel == ".." {
        bail!(
            "cache path '{rel}' reaches outside {} — write it relative to the \
             workspace root instead (that is where `cache.remote` lives, so it \
             is what every cached path is resolved against)",
            dir.display(),
        );
    }
    if !rel.is_empty()
        && let Some((policy, rule)) = filter.left_out(&rel)
    {
        if let Some(skipped) = skipped
            && !is_state_dir(path)
        {
            skipped.entry(rel.clone()).or_insert(ExcludedInput {
                path: rel,
                dir: path.is_dir(),
                policy,
                rule,
            });
        }
        return Ok(());
    }

    if path.is_dir() {
        if is_state_dir(path) {
            return Ok(());
        }
        // Sorted so the walk order — and so any error a caller sees — doesn't
        // depend on the filesystem. The hashes end up in a BTreeMap either way.
        let mut children: Vec<PathBuf> = std::fs::read_dir(path)
            .with_context(|| format!("Failed to read {}", path.display()))?
            .flatten()
            .map(|entry| entry.path())
            .collect();
        children.sort();
        for child in children {
            collect_into(dir, &child, filter, read, seen, skipped.as_deref_mut())?;
        }
        return Ok(());
    }

    if rel.is_empty() || !path.is_file() || seen.contains_key(&rel) {
        return Ok(());
    }
    let on_disk = || path.metadata().map(|m| m.len()).unwrap_or(0);
    let (sha256, size) = match read {
        Read::Nothing => (String::new(), on_disk()),
        Read::Bytes => (hash_file(path)?, on_disk()),
        Read::Code => hash_code(path)?,
    };
    seen.insert(
        rel.clone(),
        FileHash {
            path: rel,
            sha256,
            size,
        },
    );
    Ok(())
}

/// Exclude patterns, compiled once for a whole walk.
///
/// Every path a walk visits is checked against every pattern, and a step in
/// a monorepo excludes each sibling sub-workspace — eighty siblings is eighty
/// patterns. Compiling them per check made that the bulk of planning a
/// `cache.cargo` step: two glob compiles per pattern per file.
struct Excluder {
    dir: PathBuf,
    patterns: Vec<ExcludePattern>,
}

struct ExcludePattern {
    /// As written: matched exactly, and as a directory prefix.
    raw: String,
    /// `raw` without trailing slashes, plus one: the prefix test.
    prefix: String,
    /// The glob over the relative path.
    relative: Option<glob::Pattern>,
    /// The glob joined onto `dir`, matched against the full path.
    full: Option<glob::Pattern>,
}

impl Excluder {
    fn new(dir: &Path, exclude: &[String]) -> Self {
        let patterns = exclude
            .iter()
            .map(|pattern| {
                let normalized = normalize_glob(pattern);
                // A plain path — every sibling sub-workspace is one — matches
                // only itself and what is under it, which the prefix test
                // answers; a glob is only worth running for a glob. Joined
                // onto `dir`, a relative pattern matches just what it matches
                // on its own, so the full-path form is for absolute ones.
                let is_glob = normalized.contains(['*', '?', '[', ']', '{', '}']);
                let absolute = Path::new(&normalized).is_absolute();
                ExcludePattern {
                    raw: pattern.clone(),
                    prefix: format!("{}/", pattern.trim_end_matches('/')),
                    relative: is_glob
                        .then(|| glob::Pattern::new(&normalized).ok())
                        .flatten(),
                    full: absolute
                        .then(|| {
                            dir.join(&normalized)
                                .to_str()
                                .and_then(|full| glob::Pattern::new(full).ok())
                        })
                        .flatten(),
                }
            })
            .collect();
        Excluder {
            dir: dir.to_path_buf(),
            patterns,
        }
    }

    /// Whether `rel` (a `/`-separated path relative to `dir`) matches any
    /// pattern.
    fn matches(&self, rel: &str) -> bool {
        self.matched(rel).is_some()
    }

    /// Whether a pattern names the directory `rel`, or one above it, outright.
    fn covers(&self, rel: &str) -> bool {
        self.patterns
            .iter()
            .any(|p| rel == p.prefix.trim_end_matches('/') || rel.starts_with(&p.prefix))
    }

    /// The first pattern `rel` matches, as written.
    fn matched(&self, rel: &str) -> Option<&str> {
        // Match each pattern both as a glob over the relative path and as a
        // bare prefix, so `exclude: [target]` does what everyone expects
        // without anyone having to write `target/**/*`.
        self.patterns
            .iter()
            .find(|p| {
                rel == p.raw
                    || rel.starts_with(&p.prefix)
                    || p.relative.as_ref().is_some_and(|g| g.matches(rel))
                    || p.full
                        .as_ref()
                        .is_some_and(|g| g.matches_path(&self.dir.join(rel)))
            })
            .map(|p| p.raw.as_str())
    }
}

// ─── What the inputs leave out ──────────────────────────────────────────────

/// The policy that kept a path out of a build's inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    /// `cache.exclude` names it.
    Exclude,
    /// It belongs to another sub-workspace, which keys its own entry on it.
    Workspace,
    /// An output pattern covers it, and an output is never an input.
    Output,
    /// `cache.gitignore: true`, and git would ignore it.
    Gitignore,
}

impl Policy {
    /// How the policy is named to a person, with the rule that matched.
    pub fn describe(self, rule: &str) -> String {
        match self {
            Policy::Exclude => format!("`cache.exclude: {rule}`"),
            Policy::Workspace => format!("sub-workspace `{rule}`, which caches its own files"),
            Policy::Output => format!("output pattern `{rule}`"),
            Policy::Gitignore => ".gitignore".to_string(),
        }
    }
}

/// A path a build's `inputs` match that is not one of its inputs, and why.
///
/// A directory left out is reported once, not file by file: "`node_modules`
/// — .gitignore" is the answer somebody needs, and the hundred thousand files
/// under it are not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExcludedInput {
    pub path: String,
    /// Whether it is a directory, and so everything under it is left out.
    #[serde(default)]
    pub dir: bool,
    pub policy: Policy,
    /// The pattern or sub-workspace that matched; empty for `.gitignore`.
    #[serde(default)]
    pub rule: String,
}

impl CacheConfig {
    /// Every path the declared `inputs` match that is kept out of them, each
    /// with the policy responsible — sorted, a directory once rather than its
    /// whole subtree.
    ///
    /// The other half of [`Self::list_inputs`]. Somebody looking at a key
    /// that's missing a file they expected — a `.env` that `.gitignore`
    /// covers, a `generated/` an `exclude` swept up — would otherwise have to
    /// replay every rule in their head to find out why. A path `inputs_from`
    /// or `cargo` adds back is not reported: it *is* an input.
    pub fn excluded_inputs(&self, dir: &Path, own: Option<&str>) -> Result<Vec<ExcludedInput>> {
        if self.inputs.is_empty() {
            return Ok(Vec::new());
        }
        let kept = self.kept_by_gitignore(dir)?;
        // The same rules, in the same order, as `input_exclude` and
        // `inputs_matching` apply them.
        let filter = Filter {
            rules: vec![
                (Policy::Exclude, Excluder::new(dir, &self.exclude)),
                (
                    Policy::Workspace,
                    Excluder::new(dir, &nested_workspaces_except(dir, own)),
                ),
                (Policy::Output, Excluder::new(dir, &self.outputs)),
            ],
            kept: kept.as_deref(),
        };
        let mut seen = BTreeMap::new();
        let mut skipped = BTreeMap::new();
        walk(
            dir,
            &self.inputs,
            &filter,
            Read::Nothing,
            &mut seen,
            Some(&mut skipped),
        )?;
        if skipped.is_empty() {
            return Ok(Vec::new());
        }

        // What `inputs_from` and `cargo` add back is an input after all.
        let inputs: HashSet<String> = if self.upstream_outputs.is_empty() && self.cargo.is_none() {
            HashSet::new()
        } else {
            self.list_inputs(dir, own)?
                .into_iter()
                .map(|f| f.path)
                .collect()
        };
        // Sorted, so a directory comes before everything under it.
        let mut excluded: Vec<ExcludedInput> = Vec::new();
        for (path, item) in skipped {
            if inputs.contains(&path) {
                continue;
            }
            let under_one = excluded
                .iter()
                .rev()
                .any(|d: &ExcludedInput| d.dir && path.starts_with(&format!("{}/", d.path)));
            if !under_one {
                excluded.push(item);
            }
        }
        Ok(excluded)
    }
}

/// A short account of what was left out: each policy, how many paths, and the
/// first few of them — `2 by .gitignore (target/, node_modules/); 1 by
/// `cache.exclude: dist` (dist/)`.
pub fn describe_excluded(excluded: &[ExcludedInput]) -> String {
    const SHOWN: usize = 3;
    let mut groups: BTreeMap<(Policy, &str), Vec<&ExcludedInput>> = BTreeMap::new();
    for item in excluded {
        groups
            .entry((item.policy, item.rule.as_str()))
            .or_default()
            .push(item);
    }
    groups
        .into_iter()
        .map(|((policy, rule), items)| {
            let mut named = items
                .iter()
                .take(SHOWN)
                .map(|i| {
                    if i.dir {
                        format!("{}/", i.path)
                    } else {
                        i.path.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            if items.len() > SHOWN {
                named.push_str(&format!(", +{} more", items.len() - SHOWN));
            }
            format!("{} by {} ({named})", items.len(), policy.describe(rule))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Why a step whose inputs resolve to no file at all isn't cached.
///
/// A key over no files is a key over the command alone: the first build would
/// be served back forever, whatever the sources say. So a step like that runs
/// every time instead, and this says what to fix — with the paths the inputs
/// did match, when the trouble is that every one of them was then left out.
pub fn describe_no_inputs(excluded: &[ExcludedInput]) -> String {
    if excluded.is_empty() {
        "its `cache.inputs` match no files, so there is nothing to key on (every cache path is \
         relative to the workspace root)"
            .to_string()
    } else if excluded.iter().all(|e| e.policy == Policy::Output) {
        "every file its `cache.inputs` match is also one of its `cache.outputs`, so there is \
         nothing left to key on"
            .to_string()
    } else {
        format!(
            "its `cache.inputs` match no files once exclusions apply, so there is nothing left to \
             key on — left out: {}",
            describe_excluded(excluded)
        )
    }
}

/// One sentence about files matched by both `inputs` and `outputs`, naming the
/// first few — the same wording wherever the overlap is reported.
pub fn describe_outputs_in_inputs(files: &[String]) -> String {
    const SHOWN: usize = 5;
    let mut named = files
        .iter()
        .take(SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if files.len() > SHOWN {
        named.push_str(&format!(", and {} more", files.len() - SHOWN));
    }
    format!(
        "{} file(s) match both `cache.inputs` and `cache.outputs`, so they are treated as \
         outputs only — an output is never part of the key. Narrow `inputs` (or add them to \
         `exclude`) to say so: {named}",
        files.len()
    )
}

/// Everything that goes into a cache key, in a stable, inspectable form.
///
/// Serialized to JSON and hashed. Keeping it a real struct rather than an ad-hoc
/// string concatenation means the key is explainable: `ciabatta dry-run -v`
/// can print exactly what it hashed, which is the only way anyone ever debugs
/// "why did this miss?".
///
/// A step has exactly **three** dependencies, and all three are here:
///
/// 1. its **input files**,
/// 2. the **environment variables** it declared,
/// 3. the **outputs of the steps it needs**.
///
/// The third is what makes a graph cacheable rather than just a directory. If
/// `api:build` consumes `proto:generate`'s stubs, then a change to the stubs has
/// to invalidate the api's build — even though not one file under `packages/api`
/// moved. Folding each upstream step's output hash in here is what makes that
/// happen, and it propagates: a change at the root of the graph changes every
/// key downstream of it, exactly once.
#[derive(Debug, Clone, Serialize)]
pub struct KeyInputs {
    /// Bumped when the key derivation changes, so an old cache is missed rather
    /// than misread.
    pub version: u32,
    /// What's being cached — the workflow or workflow name.
    pub target: String,
    /// The workspace it belongs to.
    pub workspace: String,
    /// The command(s) the build runs. A changed build command must change the
    /// key even when every source file is identical.
    pub commands: Vec<String>,
    /// The hashed input files.
    pub inputs: Vec<FileHash>,
    /// The environment variables the config declared, and their values.
    pub env: BTreeMap<String, String>,
    /// The build features that were enabled — every `CIABATTA_FEAT_*` set to a
    /// truthy value, by normalized name.
    ///
    /// Unlike `env` this needs no declaring. A feature changes what a build
    /// produces, so an artifact built with one is not reusable by a build
    /// without it, and leaving that to be remembered per-workspace under
    /// `cache.env` meant one forgotten line served the wrong artifacts.
    #[serde(default)]
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub features: BTreeSet<String>,
    /// Upstream step name → the hash of that step's output set.
    #[serde(default)]
    pub upstream: BTreeMap<String, String>,
    /// For a `cache.cargo` build, `rustc -vV`: the compiler and the host it
    /// runs on. Absent for every other build, so their keys are unchanged.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toolchain: Option<String>,
}

/// Reduce a set of output hashes to one value, so a downstream step can depend
/// on "what this step produced" without carrying the whole file list.
pub fn fingerprint(outputs: &[FileHash]) -> String {
    let joined: String = outputs
        .iter()
        .map(|o| format!("{}:{}", o.path, o.sha256))
        .collect::<Vec<_>>()
        .join("\n");
    hash_bytes(joined.as_bytes())
}

/// The key-derivation version. Bump it when anything about how a key is
/// computed changes.
///
/// 2: build features joined the key. An entry stored by an earlier ciabatta
/// can't say which features produced it, so it is missed rather than trusted.
///
/// 3: input and output paths became relative to the workspace root rather than
/// to the sub-workspace. The same file is spelled differently now, so a v2
/// entry's manifest would be read against the wrong directory.
pub const KEY_VERSION: u32 = 3;

impl KeyInputs {
    /// The cache key: hex SHA-256 of the canonical JSON encoding.
    pub fn key(&self) -> Result<String> {
        let canonical =
            serde_json::to_vec(self).context("Failed to encode the cache key inputs")?;
        Ok(hash_bytes(&canonical))
    }
}

// ─── Deciding what to do ────────────────────────────────────────────────────

/// What ciabatta would do with one cacheable target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "outcome")]
pub enum Decision {
    /// Everything matches: the stored outputs are already on disk and correct,
    /// so there's nothing to do at all.
    Fresh {
        key: String,
        /// How many output files were verified.
        outputs: usize,
    },
    /// The key matches a stored entry, and its outputs would be restored.
    Hit {
        key: String,
        /// Where the entry came from.
        source: Source,
        outputs: usize,
    },
    /// The build has to run.
    Rebuild { key: String, reason: Reason },
    /// Caching isn't in play for this target.
    Uncached { reason: String },
}

impl Decision {
    /// Whether this target's build can be skipped.
    pub fn is_reuse(&self) -> bool {
        matches!(self, Decision::Fresh { .. } | Decision::Hit { .. })
    }

    /// The cache key, when one was computed.
    pub fn key(&self) -> Option<&str> {
        match self {
            Decision::Fresh { key, .. }
            | Decision::Hit { key, .. }
            | Decision::Rebuild { key, .. } => Some(key),
            Decision::Uncached { .. } => None,
        }
    }

    /// One line for the terminal.
    pub fn describe(&self) -> String {
        match self {
            Decision::Fresh { outputs, .. } => {
                format!("up to date ({outputs} output file(s) already correct)")
            }
            Decision::Hit {
                source, outputs, ..
            } => format!(
                "cache hit from {} ({outputs} file(s) to restore)",
                source.label()
            ),
            Decision::Rebuild { reason, .. } => format!("rebuild — {}", reason.describe()),
            Decision::Uncached { reason } => format!("not cached — {reason}"),
        }
    }
}

/// Where a cache entry was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Local,
    Remote,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Local => "the local cache",
            Source::Remote => "the remote cache",
        }
    }
}

/// Why a target has to be rebuilt. Every variant names something the user can
/// go and look at — "cache miss" on its own has never helped anybody.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Reason {
    /// This key has never been built.
    NeverBuilt,
    /// Input files changed since the entry was stored.
    InputsChanged {
        /// Paths that were added, removed, or edited — capped for display.
        changed: Vec<String>,
        /// How many changed in total, when more than `changed` lists.
        total: usize,
    },
    /// No input file changed, but variables that key it did — names only,
    /// since values can be secrets.
    EnvChanged { vars: Vec<String> },
    /// The entry exists, but the outputs it promised aren't on disk and can't
    /// be restored.
    OutputsMissing { missing: Vec<String> },
    /// The outputs on disk don't match what was stored — somebody edited a
    /// generated file, or a partial build left something behind.
    OutputsModified { modified: Vec<String> },
    /// The build declares no outputs, so there is nothing to restore and
    /// nothing a hit could save.
    NoOutputs,
    /// A step this one needs ran, and declares no outputs — so there is no
    /// telling whether what this step consumes moved. See
    /// [`CacheConfig::accounts_for_its_outputs`].
    UpstreamReran { steps: Vec<String> },
    /// The run was started with `--force`, which ignores the cache.
    Forced,
}

impl Reason {
    pub fn describe(&self) -> String {
        match self {
            Reason::NeverBuilt => "this input set has never been built".to_string(),
            // Neither a file nor a variable: the command, an upstream step's
            // output, or the cache settings themselves.
            Reason::InputsChanged { changed, .. } if changed.is_empty() => {
                "its key changed though no input file did — its command, an upstream step's \
                 output, or its cache settings moved"
                    .to_string()
            }
            Reason::EnvChanged { vars } => {
                format!("variable(s) it keys on changed: {}", vars.join(", "))
            }
            Reason::InputsChanged { changed, total } => {
                let listed = changed.join(", ");
                if *total > changed.len() {
                    format!("{total} input file(s) changed, including {listed}",)
                } else {
                    format!("input file(s) changed: {listed}")
                }
            }
            Reason::OutputsMissing { missing } => {
                format!("expected output(s) are missing: {}", missing.join(", "))
            }
            Reason::OutputsModified { modified } => format!(
                "output(s) have been modified since they were built: {}",
                modified.join(", ")
            ),
            Reason::NoOutputs => "no `cache.outputs` are declared, so there'd be nothing to \
                 restore (set `cache.no_outputs: true` if it writes nothing)"
                .to_string(),
            Reason::UpstreamReran { steps } => format!(
                "{} ran and declares no `cache.outputs`, so there's no telling whether what \
                 this step consumes changed (give {} `cache.outputs`, or `cache.no_outputs: \
                 true` if it writes nothing)",
                steps.join(", "),
                if steps.len() == 1 { "it" } else { "them" },
            ),
            Reason::Forced => "the run was started with --force".to_string(),
        }
    }
}

/// How many changed paths to name before summarizing.
const MAX_LISTED: usize = 5;

/// Compare a freshly computed input set against a stored manifest and say what
/// changed, in path order.
pub fn changed_inputs(stored: &[FileHash], current: &[FileHash]) -> Vec<String> {
    let stored_by_path: BTreeMap<&str, &FileHash> =
        stored.iter().map(|f| (f.path.as_str(), f)).collect();
    let current_by_path: BTreeMap<&str, &FileHash> =
        current.iter().map(|f| (f.path.as_str(), f)).collect();

    let mut changed: Vec<String> = Vec::new();
    for (path, file) in &current_by_path {
        match stored_by_path.get(path) {
            None => changed.push(format!("{path} (new)")),
            Some(before) if before.sha256 != file.sha256 => changed.push((*path).to_string()),
            Some(_) => {}
        }
    }
    for path in stored_by_path.keys() {
        if !current_by_path.contains_key(path) {
            changed.push(format!("{path} (gone)"));
        }
    }
    changed.sort();
    changed
}

/// Trim a change list down to something worth printing.
pub fn summarize(changed: Vec<String>) -> Reason {
    let total = changed.len();
    let mut listed = changed;
    listed.truncate(MAX_LISTED);
    Reason::InputsChanged {
        changed: listed,
        total,
    }
}

// ─── Planning a target ──────────────────────────────────────────────────────

/// One cacheable unit: a workspace's build, identified by the target that runs
/// it.
#[derive(Debug, Clone)]
pub struct Target {
    /// The workflow or workflow name.
    pub name: String,
    /// The workspace the build belongs to.
    pub workspace: String,
    /// The workspace root. Every `inputs`/`outputs` path is relative to it —
    /// see the module docs on why it is the root and not the member's own
    /// directory.
    pub dir: PathBuf,
    /// The step's own sub-workspace, relative to `dir`, so its files are not
    /// excluded from its own inputs. `None` for a step belonging to the root.
    pub member: Option<String>,
    /// The commands the build runs, folded into the key.
    pub commands: Vec<String>,
    /// The cache settings in force for it.
    pub config: CacheConfig,
    /// The steps this one needs, and the fingerprint of what each produced.
    ///
    /// Filled in by the runner as the graph executes — a step can't be keyed
    /// until the steps it depends on have produced something to key against.
    pub upstream: BTreeMap<String, String>,
}

/// Work out what would happen to `target`, without running or restoring
/// anything.
///
/// This is the whole of `ciabatta dry-run`, and it's also what the runner calls
/// before a build — so the preview and the real thing cannot disagree.
pub fn plan(
    target: &Target,
    env: &BTreeMap<String, String>,
    store: &store::Store,
) -> Result<Decision> {
    if let Some(reason) = target.config.why_disabled() {
        return Ok(Decision::Uncached {
            reason: reason.to_string(),
        });
    }

    let inputs = target
        .config
        .hash_inputs(&target.dir, target.member.as_deref())?;
    // Inputs were declared but resolve to no file: a glob that matches
    // nothing, or files every one of which an exclusion, an output pattern or
    // .gitignore then drops. A key over the empty set is a key over the
    // command alone, identical forever — the first build would be served back
    // whatever the sources said. Not caching is the only safe answer.
    if inputs.is_empty() {
        let excluded = target
            .config
            .excluded_inputs(&target.dir, target.member.as_deref())
            .unwrap_or_default();
        return Ok(Decision::Uncached {
            reason: describe_no_inputs(&excluded),
        });
    }
    let key_inputs = KeyInputs {
        version: KEY_VERSION,
        target: target.name.clone(),
        workspace: target.workspace.clone(),
        commands: target.commands.clone(),
        inputs,
        env: target
            .config
            .env
            .iter()
            .map(|name| (name.clone(), target.config.env_value(name, env)))
            .collect(),
        // Not declared and not per-target: every `CIABATTA_FEAT_*` in the
        // environment, read straight out of the map every caller already
        // passes. A feature is a property of the build, so deriving it here
        // means no caller can construct a `Target` that forgets it.
        features: crate::environment::features::Features::from_pairs(
            env.iter().map(|(k, v)| (k.as_str(), v.as_str())),
        )
        .key_material(),
        upstream: target.upstream.clone(),
        toolchain: target
            .config
            .cargo_resolved(&target.dir)?
            .map(|resolved| resolved.toolchain),
    };
    let key = key_inputs.key()?;

    if !target.config.accounts_for_its_outputs() {
        return Ok(Decision::Rebuild {
            key,
            reason: Reason::NoOutputs,
        });
    }

    // Remember what was hashed, so a rebuild can record it and the next miss
    // can say which of the three dependencies moved.
    let Some(entry) = store.get(&key)? else {
        // Nothing stored under this key. Say whether that's because the inputs
        // moved (the useful answer) or because it's simply never been built.
        let reason = match store.latest_for(&target.workspace, &target.name)? {
            Some(previous) => {
                let files = changed_inputs(&previous.inputs, &key_inputs.inputs);
                let vars: Vec<String> = key_inputs
                    .env
                    .keys()
                    .chain(previous.env.keys())
                    .filter(|name| key_inputs.env.get(*name) != previous.env.get(*name))
                    .cloned()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                if files.is_empty() && !vars.is_empty() {
                    Reason::EnvChanged { vars }
                } else {
                    summarize(files)
                }
            }
            None => Reason::NeverBuilt,
        };
        return Ok(Decision::Rebuild { key, reason });
    };

    // The key matched. That only says the inputs are unchanged — check the
    // outputs really are what was stored before calling it a hit.
    let mut missing: Vec<String> = Vec::new();
    let mut modified: Vec<String> = Vec::new();
    for output in &entry.outputs {
        let path = target.dir.join(&output.path);
        if !path.is_file() {
            missing.push(output.path.clone());
            continue;
        }
        if hash_file(&path)? != output.sha256 {
            modified.push(output.path.clone());
        }
    }

    if missing.is_empty() && modified.is_empty() {
        return Ok(Decision::Fresh {
            key,
            outputs: entry.outputs.len(),
        });
    }

    // Outputs are wrong on disk but the store still holds a good copy, so this
    // is a restore rather than a rebuild.
    if store.has_artifacts(&key)? {
        return Ok(Decision::Hit {
            key,
            source: Source::Local,
            outputs: entry.outputs.len(),
        });
    }

    Ok(Decision::Rebuild {
        key,
        reason: if !missing.is_empty() {
            missing.truncate(MAX_LISTED);
            Reason::OutputsMissing { missing }
        } else {
            modified.truncate(MAX_LISTED);
            Reason::OutputsModified { modified }
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ciabatta_force_in_the_environment_forces() {
        let env =
            |v: &str| std::collections::HashMap::from([(FORCE_VAR.to_string(), v.to_string())]);
        assert_eq!(forced_by(&env("true")).as_deref(), Some("true"));
        assert_eq!(forced_by(&env("1")).as_deref(), Some("1"));
        assert!(forced_by(&env("false")).is_none());
        assert!(forced_by(&env("")).is_none());
        assert!(forced_by(&std::collections::HashMap::new()).is_none());
    }

    #[test]
    fn backups_read_as_urls_or_full_entries_and_list_after_the_primary() {
        let config: crate::config::CiabattaConfig = crate::format::from_str(
            "cache:\n  remote:\n    url: http://a:8380\n    read_only: false\n    backups:\n      \
             - http://b:8380\n      - url: http://c:8380\n        tls_verify: false\n        \
             read_only: true\n      - http://a:8380/\n",
            crate::format::Format::Yaml,
        )
        .unwrap();
        let remote = config.cache.unwrap().remote.unwrap();
        let servers = remote.servers();
        let urls: Vec<&str> = servers.iter().map(|s| s.url.as_str()).collect();
        // The primary repeated as a backup is listed once.
        assert_eq!(urls, ["http://a:8380", "http://b:8380", "http://c:8380"]);
        assert!(!servers[0].backup && servers[1].backup && servers[2].backup);
        assert!(servers[1].tls_verify && !servers[2].tls_verify);
        assert!(!servers[1].read_only && servers[2].read_only);
    }

    #[test]
    fn a_url_list_is_the_primary_then_backups_ahead_of_the_backups_key() {
        let config: crate::config::CiabattaConfig = crate::format::from_str(
            "cache:\n  remote:\n    url:\n      - http://a:8380\n      - http://b:8380\n    \
             tls_verify: false\n    backups:\n      - http://c:8380\n",
            crate::format::Format::Yaml,
        )
        .unwrap();
        let remote = config.cache.unwrap().remote.unwrap();
        assert_eq!(remote.url, "http://a:8380");
        let servers = remote.servers();
        let urls: Vec<&str> = servers.iter().map(|s| s.url.as_str()).collect();
        assert_eq!(urls, ["http://a:8380", "http://b:8380", "http://c:8380"]);
        // Listed beside the primary, a backup shares its TLS setting.
        assert!(!servers[1].tls_verify && servers[2].tls_verify);

        let one: crate::config::CiabattaConfig = crate::format::from_str(
            "cache:\n  remote:\n    url: [http://a:8380]\n",
            crate::format::Format::Yaml,
        )
        .unwrap();
        let one = one.cache.unwrap().remote.unwrap();
        assert_eq!((one.url.as_str(), one.backups.len()), ("http://a:8380", 0));

        let empty: Result<crate::config::CiabattaConfig, _> = crate::format::from_str(
            "cache:\n  remote:\n    url: []\n",
            crate::format::Format::Yaml,
        );
        assert!(empty.is_err());
    }

    #[test]
    fn a_read_only_primary_makes_every_backup_read_only() {
        let remote = RemoteRef {
            url: "http://a".into(),
            read_only: true,
            backups: vec![BackupRef {
                url: "http://b".into(),
                tls_verify: true,
                read_only: false,
            }],
            ..Default::default()
        };
        assert!(remote.servers().iter().all(|s| s.read_only));
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ciab_cache_{name}_{}", std::process::id()));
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
    fn a_directory_pattern_reaches_every_file_below_it() {
        let dir = scratch("nested");
        write(&dir, "src/main.rs", "fn main() {}");
        write(&dir, "src/a/b/c/deep.rs", "// deep");
        write(&dir, "src/a/b/other.rs", "// other");

        // The three spellings of "everything under src" must agree. A pattern
        // that silently matched nothing would leave a build keyed on an empty
        // input set — which hits forever.
        let bare = hash_matching(&dir, &["src".to_string()], &[]).unwrap();
        let slashed = hash_matching(&dir, &["src/".to_string()], &[]).unwrap();
        let globbed = hash_matching(&dir, &["src/**/*".to_string()], &[]).unwrap();

        assert_eq!(bare.len(), 3, "a bare directory means the tree below it");
        assert_eq!(bare, slashed);
        assert_eq!(bare, globbed);
        assert!(bare.iter().any(|f| f.path == "src/a/b/c/deep.rs"));

        // Paths are `/`-separated whatever the platform, so a key computed on
        // Windows matches one computed on Linux.
        assert!(bare.iter().all(|f| !f.path.contains('\\')));

        // Excluding a directory excludes the tree below it.
        let trimmed = hash_matching(&dir, &["src".to_string()], &["src/a/b".to_string()]).unwrap();
        assert_eq!(
            trimmed.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
            vec!["src/main.rs"]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A super-workspace's globs cannot help but sweep up its members. Each
    /// member owns its own cache entry, so counting its files again upstream
    /// means the root never hits and the work is done twice.
    #[test]
    fn a_super_workspace_ignores_its_sub_workspaces() {
        let dir = scratch("members");
        write(&dir, "tools/shared.sh", "# shared");
        write(
            &dir,
            "packages/api/.ciabatta/ciabatta.yaml",
            "workspace:\n  name: api\n",
        );
        write(&dir, "packages/api/src/main.rs", "fn main() {}");
        write(&dir, "packages/api/nested/deep.rs", "// still the api's");
        write(&dir, "packages/loose/notes.md", "not a workspace");

        assert_eq!(
            nested_workspaces_except(&dir, None),
            vec!["packages/api".to_string()]
        );

        let config = CacheConfig {
            enabled: Some(true),
            inputs: vec![".".to_string()],
            ..Default::default()
        };
        let inputs = config.hash_inputs(&dir, None).unwrap();
        let paths: Vec<&str> = inputs.iter().map(|f| f.path.as_str()).collect();

        assert!(paths.contains(&"tools/shared.sh"));
        assert!(
            paths.contains(&"packages/loose/notes.md"),
            "a plain directory is still the super-workspace's to claim"
        );
        assert!(
            !paths.iter().any(|p| p.starts_with("packages/api/")),
            "a member's files belong to the member: {paths:?}"
        );

        // Outputs are not filtered the same way: a generator writing stubs into
        // the package that consumes them must still be able to record them.
        let producing = CacheConfig {
            outputs: vec!["packages/api/nested/**/*".to_string()],
            ..Default::default()
        };
        assert_eq!(producing.hash_outputs(&dir).unwrap().len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The member's *own* build is the exception to that exclusion.
    ///
    /// Its inputs are named through the root (`packages/api/src/**/*`), so
    /// excluding every member from every step would exclude the step's entire
    /// reason for existing — leaving it keyed on nothing, which hits forever.
    /// Members nested in members: inside the step's own one they are still
    /// somebody else's; inside somebody else's they go with it. The scan is
    /// shared by every step of a plan, so this is worked out from one list.
    #[test]
    fn nested_members_are_excluded_by_whoever_contains_them() {
        let dir = scratch("nestednest");
        for member in ["api", "api/plugins/auth", "web", "web/extras/lib"] {
            write(
                &dir,
                &format!("{member}/.ciabatta/ciabatta.yaml"),
                "workspace: {}\n",
            );
        }
        let mut except_api = nested_workspaces_except(&dir, Some("api"));
        except_api.sort();
        assert_eq!(except_api, ["api/plugins/auth", "web"]);
        let mut root = nested_workspaces_except(&dir, None);
        root.sort();
        assert_eq!(root, ["api", "web"]);
        // Planning remembers the scan; the answer is the same through it.
        scope::planning(|| {
            let mut again = nested_workspaces_except(&dir, Some("api"));
            again.sort();
            assert_eq!(again, except_api);
            assert_eq!(nested_workspaces_except(&dir, Some("web")).len(), 2);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ciabatta's own store and history are never inputs or worth walking —
    /// whether or not the project's `.gitignore` says so.
    #[test]
    fn the_cache_store_is_never_an_input() {
        let dir = scratch("statedirs");
        write(&dir, "src/main.rs", "fn main() {}");
        write(&dir, ".ciabatta/ciabatta.yaml", "workspace: {}\n");
        write(&dir, ".ciabatta/cache/entries/abc.json", "{}");
        write(&dir, ".ciabatta/history/workflows.json", "{}");
        write(&dir, "api/.ciabatta/cache/artifacts/x", "blob");
        let config = CacheConfig {
            enabled: Some(true),
            inputs: vec![".".to_string()],
            ..Default::default()
        };
        let read: Vec<String> = config
            .list_inputs(&dir, None)
            .unwrap()
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert!(
            read.contains(&".ciabatta/ciabatta.yaml".to_string()),
            "{read:?}"
        );
        assert!(
            read.iter()
                .all(|p| !p.contains("/cache/") && !p.contains("history")),
            "{read:?}"
        );
        let kept = not_ignored(&dir).unwrap();
        assert!(
            !kept.iter().any(|p| p.contains(".ciabatta/cache")),
            "{kept:?}"
        );
        assert!(
            every_path(&dir)
                .unwrap()
                .iter()
                .all(|(p, _)| !p.contains(".ciabatta/cache"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Compiled once, exclude patterns still mean what they did: a plain path
    /// and everything under it, a glob, and an absolute pattern.
    #[test]
    fn exclude_patterns_match_as_paths_globs_and_absolute_paths() {
        let dir = Path::new("/work");
        let mut patterns = vec![
            "dist".to_string(),
            "gen/".to_string(),
            "**/*.log".to_string(),
        ];
        // `/work` is only absolute where paths start at `/`.
        if cfg!(unix) {
            patterns.push("/work/vendor/*".to_string());
        }
        let exclude = Excluder::new(dir, &patterns);
        for (rel, excluded) in [
            ("dist", true),
            ("dist/app.js", true),
            ("distant/x", false),
            ("gen/a.rs", true),
            ("src/debug.log", true),
            ("src/main.rs", false),
            ("vendor/lib", cfg!(unix)),
        ] {
            assert_eq!(exclude.matches(rel), excluded, "{rel}");
        }
    }

    #[test]
    fn a_members_own_files_survive_the_nested_workspace_exclusion() {
        let dir = scratch("ownmember");
        write(
            &dir,
            "packages/api/.ciabatta/ciabatta.yaml",
            "workspace:\n  name: api\n",
        );
        write(
            &dir,
            "packages/web/.ciabatta/ciabatta.yaml",
            "workspace:\n  name: web\n",
        );
        write(&dir, "packages/api/src/main.rs", "fn main() {}");
        write(&dir, "packages/web/src/app.ts", "export {}");

        // Everyone but the api is still somebody else's entry.
        assert_eq!(
            nested_workspaces_except(&dir, Some("packages/api")),
            vec!["packages/web".to_string()]
        );

        let config = CacheConfig {
            enabled: Some(true),
            inputs: vec!["packages/api/src/**/*".to_string()],
            ..Default::default()
        };
        let paths: Vec<String> = config
            .hash_inputs(&dir, Some("packages/api"))
            .unwrap()
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert_eq!(paths, vec!["packages/api/src/main.rs".to_string()]);

        // Without it, the same declaration matches nothing at all — the silent
        // failure this exists to prevent.
        assert!(config.hash_inputs(&dir, None).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A path that climbs out of the workspace root is refused.
    ///
    /// `strip_prefix` is lexical, so `root/../sibling` used to strip to
    /// `../sibling` and be stored in the manifest verbatim. Joining that onto
    /// the entry's artifact directory walked back out of it, so every key for
    /// that target wrote its output to one shared location and restoring one
    /// entry handed back another's file. The remote cache rejects such a path
    /// outright, so those steps could never be shared at all.
    #[test]
    fn a_pattern_climbing_out_of_the_root_is_refused_not_stored() {
        let dir = scratch("escape");
        write(&dir, "workspace/src/main.rs", "fn main() {}");
        write(&dir, "outside/secret.txt", "not ours");

        let root = dir.join("workspace");
        let err = hash_matching(&root, &["../outside/*.txt".to_string()], &[])
            .expect_err("a path leaving the root must not be silently stored");
        let message = format!("{err:#}");
        assert!(
            message.contains("reaches outside"),
            "the error has to name the problem: {message}"
        );

        // And the ordinary case is untouched.
        assert_eq!(
            hash_matching(&root, &["src/**/*".to_string()], &[])
                .unwrap()
                .len(),
            1
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A workflow's `env:` and `required_env` key the cache without being
    /// repeated under `cache.env`, and a required value — a token, usually —
    /// goes in as a digest, never as written.
    #[test]
    fn a_steps_env_and_required_env_key_it_without_cache_env() {
        let step = crate::run::RunStep {
            name: "build".into(),
            env: [("MODE".to_string(), "release".to_string())]
                .into_iter()
                .collect(),
            required_env: vec!["API_TOKEN".into(), "MODE".into()],
            ..Default::default()
        };
        let config = CacheConfig {
            env: vec!["PROFILE".into()],
            ..Default::default()
        }
        .with_step_env(&step);
        assert_eq!(config.env, vec!["API_TOKEN", "MODE", "PROFILE"]);
        // MODE's value is written in the file, so it isn't treated as secret.
        assert_eq!(config.secret_env, vec!["API_TOKEN"]);

        let env: BTreeMap<String, String> = [
            ("API_TOKEN".to_string(), "hunter2".to_string()),
            ("MODE".to_string(), "release".to_string()),
        ]
        .into_iter()
        .collect();
        let token = config.env_value("API_TOKEN", &env);
        assert!(token.starts_with("sha256:") && !token.contains("hunter2"));
        assert_eq!(config.env_value("MODE", &env), "release");
        assert_eq!(config.env_value("PROFILE", &env), "");

        // And the key moves when either changes.
        let dir = scratch("stepenv");
        write(&dir, "src/main.rs", "fn main() {}");
        let target = |config: &CacheConfig| Target {
            name: "build".into(),
            workspace: ".".into(),
            dir: dir.clone(),
            member: None,
            commands: vec!["make".into()],
            config: CacheConfig {
                enabled: Some(true),
                inputs: vec!["src".into()],
                outputs: vec!["out".into()],
                ..config.clone()
            },
            upstream: BTreeMap::new(),
        };
        let store = store::Store::at(dir.join(".store")).unwrap();
        let key = |env: &BTreeMap<String, String>| {
            plan(&target(&config), env, &store)
                .unwrap()
                .key()
                .unwrap()
                .to_string()
        };
        let base = key(&env);
        let mut other_token = env.clone();
        other_token.insert("API_TOKEN".into(), "different".into());
        let mut other_mode = env.clone();
        other_mode.insert("MODE".into(), "debug".into());
        assert_ne!(base, key(&other_token));
        assert_ne!(base, key(&other_mode));
        assert_eq!(base, key(&env));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_double_star_glued_to_text_is_rewritten_into_whole_components() {
        assert_eq!(normalize_glob("**.json"), "**/*.json");
        assert_eq!(normalize_glob("config/**.json"), "config/**/*.json");
        assert_eq!(normalize_glob("assets/img**"), "assets/img*/**");
        assert_eq!(normalize_glob("a**b"), "a*/**/*b");
        assert_eq!(normalize_glob("***.json"), "**/*.json");
        // Already strict: untouched.
        assert_eq!(normalize_glob("src/**/*.rs"), "src/**/*.rs");
        assert_eq!(normalize_glob("dist/**"), "dist/**");
        assert_eq!(normalize_glob("*.json"), "*.json");
    }

    /// `**.json` used to be refused outright as an invalid pattern.
    #[test]
    fn a_double_star_extension_pattern_matches_at_every_depth() {
        let dir = scratch("double-star-ext");
        write(&dir, "package.json", "{}");
        write(&dir, "config/app.json", "{}");
        write(&dir, "config/deep/more.json", "{}");
        write(&dir, "config/readme.md", "# no");

        let all = hash_matching(&dir, &["**.json".to_string()], &[]).unwrap();
        let paths: Vec<&str> = all.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            vec!["config/app.json", "config/deep/more.json", "package.json"]
        );

        let under = hash_matching(&dir, &["config/**.json".to_string()], &[]).unwrap();
        assert_eq!(under.len(), 2);

        // And as an exclude.
        let kept = hash_matching(&dir, &["config".to_string()], &["**.json".to_string()]).unwrap();
        let kept: Vec<&str> = kept.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(kept, vec!["config/readme.md"]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Listing must see exactly what hashing sees, or a summary would describe
    /// a different build from the one that runs.
    #[test]
    fn listing_matches_hashing_without_reading_a_byte() {
        let dir = scratch("listing");
        write(&dir, "src/a.rs", "fn a() {}");
        write(&dir, "src/b/c.rs", "fn c() {}");

        let patterns = vec!["src".to_string()];
        let hashed = hash_matching(&dir, &patterns, &[]).unwrap();
        let listed = list_matching(&dir, &patterns, &[]).unwrap();

        assert_eq!(
            hashed.iter().map(|f| &f.path).collect::<Vec<_>>(),
            listed.iter().map(|f| &f.path).collect::<Vec<_>>()
        );
        assert_eq!(
            hashed.iter().map(|f| f.size).sum::<u64>(),
            listed.iter().map(|f| f.size).sum::<u64>()
        );
        assert!(listed.iter().all(|f| f.sha256.is_empty()));
        assert!(hashed.iter().all(|f| !f.sha256.is_empty()));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `gitignore: true` drops what git would ignore — nested `.gitignore`s
    /// and negations included — and keeps dot-files that aren't ignored.
    #[test]
    fn gitignore_keeps_build_output_out_of_inputs() {
        let dir = scratch("gitignore");
        write(&dir, ".gitignore", "target/\n*.log\n!keep.log\n");
        write(&dir, "crates/api/src/main.rs", "fn main() {}");
        write(&dir, "crates/api/target/debug/api", "binary");
        write(&dir, "crates/api/.gitignore", "generated/\n");
        write(&dir, "crates/api/generated/out.rs", "// derived");
        write(&dir, "crates/api/build.log", "noise");
        write(&dir, "crates/api/keep.log", "wanted");
        write(&dir, ".cargo/config.toml", "[build]");

        let mut config = CacheConfig {
            enabled: Some(true),
            inputs: vec!["crates/**/*".to_string(), ".cargo/**/*".to_string()],
            ..Default::default()
        };
        let everything: Vec<String> = config
            .hash_inputs(&dir, None)
            .unwrap()
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert!(everything.contains(&"crates/api/target/debug/api".to_string()));

        config.gitignore = Some(true);
        let hashed: Vec<String> = config
            .hash_inputs(&dir, None)
            .unwrap()
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert_eq!(
            hashed,
            vec![
                ".cargo/config.toml",
                "crates/api/.gitignore",
                "crates/api/keep.log",
                "crates/api/src/main.rs",
            ]
        );
        let listed: Vec<String> = config
            .list_inputs(&dir, None)
            .unwrap()
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert_eq!(hashed, listed);

        // Outputs are never filtered: they live in ignored directories.
        config.outputs = vec!["crates/api/target/debug/api".to_string()];
        assert_eq!(config.hash_outputs(&dir).unwrap().len(), 1);

        // Nor is what an upstream step wrote, read through `inputs_from`.
        config.outputs.clear();
        config.upstream_outputs = vec!["crates/api/generated".to_string()];
        let hashed: Vec<String> = config
            .hash_inputs(&dir, None)
            .unwrap()
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert!(
            hashed.contains(&"crates/api/generated/out.rs".to_string()),
            "{hashed:?}"
        );
        assert!(!hashed.contains(&"crates/api/build.log".to_string()));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A level that doesn't mention `gitignore` inherits it.
    #[test]
    fn gitignore_is_inherited_by_a_step_that_does_not_mention_it() {
        let workflow = CacheConfig {
            gitignore: Some(true),
            ..Default::default()
        };
        let step = CacheConfig {
            env: vec!["PROFILE".to_string()],
            ..Default::default()
        };
        assert_eq!(
            graph::effective(Some(&workflow), Some(&step)).gitignore,
            Some(true)
        );
    }

    /// The point of `sha_without_comments`: the inputs — path, hash and size,
    /// all of which are in the key — don't move when only comments do.
    #[test]
    fn a_comment_does_not_move_inputs_keyed_on_their_code() {
        let dir = scratch("nocomments");
        write(&dir, "src/a.rs", "fn a() {}\n");
        write(&dir, "src/notes.txt", "// a\n");
        write(&dir, "gen/b.rs", "fn b() {}\n");
        let bytes = CacheConfig {
            enabled: Some(true),
            inputs: vec!["src".into()],
            upstream_outputs: vec!["gen".into()],
            ..Default::default()
        };
        let code = CacheConfig {
            sha_without_comments: Some(true),
            ..bytes.clone()
        };
        let of = |config: &CacheConfig| config.hash_inputs(&dir, None).unwrap();
        assert_eq!(of(&code), of(&bytes), "nothing to take out yet");

        let (code_before, bytes_before) = (of(&code), of(&bytes));
        write(&dir, "src/a.rs", "// What a is for.\n\nfn a() {} // a\n");
        assert_eq!(of(&code), code_before);
        assert_ne!(of(&bytes), bytes_before);
        // Asked for both ways within one plan, each gets its own answer.
        scope::planning(|| assert_ne!(of(&code), of(&bytes)));

        write(&dir, "src/a.rs", "fn a() { b() }\n");
        assert_ne!(of(&code), code_before);

        // What isn't source, and what an earlier step wrote, count in full.
        write(&dir, "src/a.rs", "fn a() {}\n");
        assert_eq!(of(&code), code_before);
        write(&dir, "src/notes.txt", "// b\n");
        assert_ne!(of(&code), code_before);
        write(&dir, "src/notes.txt", "// a\n");
        write(&dir, "gen/b.rs", "fn b() {} // b\n");
        assert_ne!(of(&code), code_before);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn caching_is_off_until_it_is_asked_for() {
        let off = CacheConfig::default();
        assert!(off.why_disabled().unwrap().contains("caching is off"));

        // Enabled but with nothing to hash is not a cache — every build would
        // key identically and the first result would be served forever.
        let empty = CacheConfig {
            enabled: Some(true),
            ..Default::default()
        };
        assert!(empty.why_disabled().unwrap().contains("cache.inputs"));

        let real = CacheConfig {
            enabled: Some(true),
            inputs: vec!["src/**/*".into()],
            ..Default::default()
        };
        assert!(real.why_disabled().is_none());
    }

    #[test]
    fn hashing_is_stable_sorted_and_content_addressed() {
        let dir = scratch("hash");
        write(&dir, "src/a.rs", "fn a() {}");
        write(&dir, "src/b.rs", "fn b() {}");
        write(&dir, "target/junk.o", "binary");

        let patterns = vec!["src/**/*.rs".to_string(), "target/**/*".to_string()];
        let all = hash_matching(&dir, &patterns, &[]).unwrap();
        let paths: Vec<&str> = all.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["src/a.rs", "src/b.rs", "target/junk.o"]);

        // Excluding by bare directory name is what everyone expects to work.
        let excluded = hash_matching(&dir, &patterns, &["target".to_string()]).unwrap();
        let paths: Vec<&str> = excluded.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["src/a.rs", "src/b.rs"]);

        // Same contents → same hash; changed contents → different hash.
        let again = hash_matching(&dir, &patterns, &["target".to_string()]).unwrap();
        assert_eq!(excluded, again);
        write(&dir, "src/a.rs", "fn a() { changed }");
        let after = hash_matching(&dir, &patterns, &["target".to_string()]).unwrap();
        assert_ne!(excluded[0].sha256, after[0].sha256);
        assert_eq!(excluded[1].sha256, after[1].sha256, "b.rs didn't move");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `cache init` proposes `outputs: dist/**/*` alongside `exclude: dist`,
    /// so applying `exclude` to outputs would erase them — and a build with no
    /// outputs is never cached at all. The two must stay separate.
    #[test]
    fn exclude_filters_inputs_and_never_outputs() {
        let dir = scratch("exclude_scope");
        write(&dir, "src/main.rs", "fn main() {}");
        write(&dir, "dist/app", "compiled");

        let config = CacheConfig {
            enabled: Some(true),
            inputs: vec!["src/**/*".into(), "dist/**/*".into()],
            outputs: vec!["dist/**/*".into()],
            exclude: vec!["dist".into()],
            ..Default::default()
        };

        let inputs = config.hash_inputs(&dir, None).unwrap();
        assert_eq!(
            inputs.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
            vec!["src/main.rs"],
            "build output under an inputs glob must not count as an input"
        );

        let outputs = config.hash_outputs(&dir).unwrap();
        assert_eq!(
            outputs.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
            vec!["dist/app"],
            "excluding an output directory must not erase the outputs themselves"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_trailing_double_star_matches_everything_under_the_directory() {
        let dir = scratch("double_star");
        write(&dir, "schemas/storage.json", "{}");
        write(&dir, "schemas/nested/more.json", "{}");
        write(&dir, "other.txt", "x");
        let config = CacheConfig {
            inputs: vec!["schemas/**".into()],
            ..Default::default()
        };
        let paths: Vec<String> = config
            .list_inputs(&dir, None)
            .unwrap()
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert_eq!(
            paths,
            vec!["schemas/nested/more.json", "schemas/storage.json"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_key_covers_inputs_commands_and_declared_env() {
        let base = KeyInputs {
            version: KEY_VERSION,
            target: "build".into(),
            workspace: "api".into(),
            commands: vec!["cargo build".into()],
            inputs: vec![FileHash {
                path: "src/a.rs".into(),
                sha256: "abc".into(),
                size: 9,
            }],
            env: BTreeMap::new(),
            features: BTreeSet::new(),
            upstream: BTreeMap::new(),
            toolchain: None,
        };
        let key = base.key().unwrap();
        assert_eq!(key.len(), 64, "a hex SHA-256");

        // Recomputing the same inputs gives the same key.
        assert_eq!(base.key().unwrap(), key);

        // A changed build command must change the key even with identical files.
        let mut other = base.clone();
        other.commands = vec!["cargo build --release".into()];
        assert_ne!(other.key().unwrap(), key);

        // So must a declared environment variable's value.
        let mut with_env = base.clone();
        with_env.env.insert("PROFILE".into(), "release".into());
        assert_ne!(with_env.key().unwrap(), key);

        // And a changed input file.
        let mut edited = base.clone();
        edited.inputs[0].sha256 = "def".into();
        assert_ne!(edited.key().unwrap(), key);
    }

    /// An output is never an input. With `inputs: ["."]` and no `exclude`,
    /// the build's own output used to land in its key: the first run keyed on
    /// a tree without it, and every later run on a tree with it, so the step
    /// never hit. Now the output is left out — the key is the same before and
    /// after the build — and the overlap is reported.
    #[test]
    fn an_output_is_never_part_of_the_key_and_the_overlap_is_reported() {
        let root = scratch("outputs_not_inputs");
        let work = root.join("api");
        std::fs::create_dir_all(&work).unwrap();
        write(&work, "src/main.rs", "fn main() {}");
        let store = store::Store::at(root.join("cache")).unwrap();
        let target = Target {
            name: "build".into(),
            workspace: "api".into(),
            dir: work.clone(),
            member: None,
            commands: vec!["make".into()],
            config: CacheConfig {
                enabled: Some(true),
                inputs: vec![".".into()],
                outputs: vec!["dist/**/*".into(), "bin/app".into()],
                ..Default::default()
            },
            upstream: BTreeMap::new(),
        };
        let env = BTreeMap::new();

        let before = plan(&target, &env, &store).unwrap();
        let key = before.key().unwrap().to_string();
        assert!(
            target
                .config
                .outputs_in_inputs(&work, None)
                .unwrap()
                .is_empty()
        );

        // The build writes its outputs inside what `inputs` covers.
        write(&work, "dist/app.js", "built");
        write(&work, "dist/app.css", "built");
        write(&work, "bin/app", "built");
        let hashed: Vec<String> = target
            .config
            .hash_inputs(&work, None)
            .unwrap()
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert_eq!(hashed, vec!["src/main.rs"]);
        assert_eq!(
            target.config.outputs_in_inputs(&work, None).unwrap(),
            vec!["bin/app", "dist/app.css", "dist/app.js"]
        );

        // Same key after the build as before it — the bug this fixes.
        let after = plan(&target, &env, &store).unwrap();
        assert_eq!(after.key(), Some(key.as_str()));

        let said =
            describe_outputs_in_inputs(&target.config.outputs_in_inputs(&work, None).unwrap());
        assert!(said.starts_with("3 file(s) match both"), "{said}");
        assert!(said.contains("dist/app.js"), "{said}");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// When every input is also an output there is nothing left to key on,
    /// and an empty key would hit forever — so the step isn't cached at all.
    #[test]
    fn a_step_whose_inputs_are_all_outputs_is_not_cached() {
        let root = scratch("all_outputs");
        let work = root.join("api");
        write(&work, "dist/app.js", "built");
        let store = store::Store::at(root.join("cache")).unwrap();
        let target = Target {
            name: "build".into(),
            workspace: "api".into(),
            dir: work.clone(),
            member: None,
            commands: vec!["make".into()],
            config: CacheConfig {
                enabled: Some(true),
                inputs: vec!["dist/**/*".into()],
                outputs: vec!["dist".into()],
                ..Default::default()
            },
            upstream: BTreeMap::new(),
        };
        match plan(&target, &BTreeMap::new(), &store).unwrap() {
            Decision::Uncached { reason } => {
                assert!(reason.contains("nothing left to key on"), "{reason}")
            }
            other => panic!("expected uncached, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    fn zero_input_target(work: &Path, config: CacheConfig) -> Target {
        Target {
            name: "build".into(),
            workspace: ".".into(),
            dir: work.to_path_buf(),
            member: None,
            commands: vec!["make".into()],
            config: CacheConfig {
                enabled: Some(true),
                outputs: vec!["out/app".into()],
                ..config
            },
            upstream: BTreeMap::new(),
        }
    }

    /// Inputs that resolve to no file key on the command alone, so the first
    /// build would be handed back forever. Such a step is not cached — before
    /// its first build, and after one too.
    #[test]
    fn inputs_that_match_no_file_are_not_cached() {
        let root = scratch("zero_inputs");
        write(&root, "src/main.rs", "fn main() {}");
        write(&root, "out/app", "built");
        let store = store::Store::at(root.join(".store")).unwrap();
        let target = zero_input_target(
            &root,
            CacheConfig {
                // Written from inside a package that isn't there.
                inputs: vec!["packages/app/src/**/*.rs".into()],
                ..Default::default()
            },
        );
        match plan(&target, &BTreeMap::new(), &store).unwrap() {
            Decision::Uncached { reason } => {
                assert!(reason.contains("match no files"), "{reason}");
                assert!(reason.contains("workspace root"), "{reason}");
            }
            other => panic!("expected uncached, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// When the inputs did match files and a policy took every one, the
    /// reason names the policy and what it took.
    #[test]
    fn inputs_all_left_out_say_which_rule_took_them() {
        let root = scratch("zero_inputs_ignored");
        write(&root, ".gitignore", "generated/\n");
        write(&root, "generated/schema.json", "{}");
        write(&root, "vendor/lib.c", "int x;");
        let store = store::Store::at(root.join(".store")).unwrap();
        let target = zero_input_target(
            &root,
            CacheConfig {
                inputs: vec!["generated/**".into(), "vendor".into()],
                exclude: vec!["vendor".into()],
                gitignore: Some(true),
                ..Default::default()
            },
        );
        match plan(&target, &BTreeMap::new(), &store).unwrap() {
            Decision::Uncached { reason } => {
                assert!(reason.contains("once exclusions apply"), "{reason}");
                assert!(reason.contains("by .gitignore (generated/)"), "{reason}");
                assert!(
                    reason.contains("by `cache.exclude: vendor` (vendor/)"),
                    "{reason}"
                );
            }
            other => panic!("expected uncached, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Each path left out is reported once, against the first rule that took
    /// it, and a directory stands for everything under it.
    #[test]
    fn excluded_inputs_name_each_policy_once_per_path() {
        let root = scratch("excluded_inputs");
        write(&root, ".gitignore", ".env\nnode_modules/\n");
        write(&root, ".env", "SECRET=1");
        write(&root, "src/main.ts", "main()");
        write(&root, "src/gen/types.ts", "type A = 1");
        write(&root, "node_modules/a/index.js", "a");
        write(&root, "node_modules/b/index.js", "b");
        write(&root, "out/app", "built");
        let config = CacheConfig {
            enabled: Some(true),
            inputs: vec![".".into()],
            outputs: vec!["out".into()],
            exclude: vec!["src/gen".into()],
            gitignore: Some(true),
            ..Default::default()
        };
        let excluded = config.excluded_inputs(&root, None).unwrap();
        let summary: Vec<(&str, bool, Policy, &str)> = excluded
            .iter()
            .map(|e| (e.path.as_str(), e.dir, e.policy, e.rule.as_str()))
            .collect();
        assert_eq!(
            summary,
            vec![
                (".env", false, Policy::Gitignore, ""),
                ("node_modules", true, Policy::Gitignore, ""),
                ("out", true, Policy::Output, "out"),
                ("src/gen", true, Policy::Exclude, "src/gen"),
            ]
        );
        // And what is left is exactly the one source file (plus .gitignore).
        let inputs: Vec<String> = config
            .list_inputs(&root, None)
            .unwrap()
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert_eq!(inputs, vec![".gitignore", "src/main.ts"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A glob that spells out each file — `src/**/*` — still reports an
    /// excluded directory once, not every file glob found beneath it.
    #[test]
    fn a_glob_reaching_into_an_excluded_directory_reports_it_once() {
        let root = scratch("excluded_glob");
        write(&root, "src/main.rs", "fn main() {}");
        write(&root, "src/gen/a.rs", "");
        write(&root, "src/gen/deep/b.rs", "");
        let config = CacheConfig {
            enabled: Some(true),
            inputs: vec!["src/**/*".into()],
            exclude: vec!["src/gen".into()],
            ..Default::default()
        };
        let excluded = config.excluded_inputs(&root, None).unwrap();
        assert_eq!(excluded.len(), 1, "{excluded:?}");
        assert_eq!(excluded[0].path, "src/gen");
        assert!(excluded[0].dir);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `**` is expanded here rather than by `glob`, and has to find exactly
    /// what `glob` would: a different answer is a different key.
    #[test]
    fn a_double_star_finds_what_glob_does() {
        let root = scratch("descend_parity");
        for file in [
            "a.ts",
            "src/a.ts",
            "src/deep/b.ts",
            "src/deep/b.js",
            "src/deep/[x]/c.ts",
            "src/dir.ts/inner.md",
            "src/dist/out.ts",
            "pkg/one/src/x.ts",
            "pkg/one/dist/y.ts",
            "pkg/two/src/sub/z.ts",
            ".hidden/h.ts",
        ] {
            write(&root, file, file);
        }
        for exclude in [vec![], vec!["src/deep"], vec!["**/dist"], vec!["pkg/*"]] {
            let exclude: Vec<String> = exclude.into_iter().map(String::from).collect();
            for pattern in [
                "**/*",
                "**/*.ts",
                "**/a.ts",
                "src/**/*",
                "src/**/*.ts",
                "pkg/*/**/*.ts",
                "**/src/*.ts",
                "**/src/**/*.ts",
                "**/[bx].*",
                "a.ts/**/*",
                "missing/**/*",
            ] {
                let filter = Filter {
                    rules: vec![(Policy::Exclude, Excluder::new(&root, &exclude))],
                    kept: None,
                };
                let mut expected = BTreeMap::new();
                let full = root.join(pattern);
                for path in glob::glob(full.to_str().unwrap()).unwrap().flatten() {
                    collect_into(&root, &path, &filter, Read::Nothing, &mut expected, None)
                        .unwrap();
                }
                let expected: Vec<String> = expected.into_keys().collect();
                let found: Vec<String> = list_matching(&root, &[pattern.into()], &exclude)
                    .unwrap()
                    .into_iter()
                    .map(|f| f.path)
                    .collect();
                assert_eq!(found, expected, "{pattern} without {exclude:?}");
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `**/*` never opens a directory that is ignored or excluded outright.
    /// Here opening one is an error; in a real checkout it is `node_modules/`,
    /// and seconds.
    #[cfg(unix)]
    #[test]
    fn a_double_star_stays_out_of_what_is_left_out() {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("descend_prunes");
        write(&root, ".gitignore", "node_modules/\n");
        write(&root, "src/main.ts", "main()");
        write(&root, "src/gen/a.ts", "a");
        write(&root, "node_modules/a/index.ts", "a");
        write(&root, ".ciabatta/cache/blob.ts", "a");
        let closed = ["src/gen", "node_modules", ".ciabatta/cache"].map(|d| root.join(d));
        let allow = |mode| {
            for dir in &closed {
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
            }
        };
        let config = CacheConfig {
            enabled: Some(true),
            inputs: vec!["**/*".into()],
            exclude: vec!["src/gen".into()],
            gitignore: Some(true),
            ..Default::default()
        };
        // The ignore walk itself lists `src/gen`, so it goes first.
        let (inputs, excluded) = scope::planning(|| {
            not_ignored(&root).unwrap();
            allow(0o000);
            let inputs = config.list_inputs(&root, None);
            let excluded = config.excluded_inputs(&root, None);
            allow(0o755);
            (inputs.unwrap(), excluded.unwrap())
        });
        let inputs: Vec<String> = inputs.into_iter().map(|f| f.path).collect();
        assert_eq!(inputs, [".gitignore", "src/main.ts"]);
        let excluded: Vec<String> = excluded.into_iter().map(|e| e.path).collect();
        assert_eq!(excluded, ["node_modules", "src/gen"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The listing, many: the warning names the first few and counts the rest.
    #[test]
    fn the_overlap_warning_names_a_few_and_counts_the_rest() {
        let files: Vec<String> = (0..8).map(|i| format!("dist/{i}.js")).collect();
        let said = describe_outputs_in_inputs(&files);
        assert!(said.contains("dist/4.js, and 3 more"), "{said}");
        assert!(!said.contains("dist/5.js"), "{said}");
    }

    /// A full pass over the decision table: never built → rebuild, built and
    /// intact → fresh, outputs deleted → restore, inputs edited → rebuild with
    /// the changed file named.
    #[test]
    fn the_plan_walks_the_whole_decision_table() {
        let root = scratch("plan");
        let work = root.join("api");
        std::fs::create_dir_all(&work).unwrap();
        write(&work, "src/main.rs", "fn main() {}");
        let store = store::Store::at(root.join("cache")).unwrap();

        let target = Target {
            name: "build".into(),
            workspace: "api".into(),
            dir: work.clone(),
            member: None,
            commands: vec!["make".into()],
            config: CacheConfig {
                enabled: Some(true),
                inputs: vec!["src/**/*.rs".into()],
                outputs: vec!["dist/**/*".into()],
                ..Default::default()
            },
            upstream: BTreeMap::new(),
        };
        let env = BTreeMap::new();

        // 1. Nothing has ever been built.
        let decision = plan(&target, &env, &store).unwrap();
        let key = decision.key().unwrap().to_string();
        assert_eq!(
            decision,
            Decision::Rebuild {
                key: key.clone(),
                reason: Reason::NeverBuilt
            }
        );
        assert!(!decision.is_reuse());

        // Build it, and store what came out.
        write(&work, "dist/app", "compiled");
        let inputs = hash_matching(&work, &target.config.inputs, &[]).unwrap();
        let outputs = hash_matching(&work, &target.config.outputs, &[]).unwrap();
        store
            .put(
                &key,
                &work,
                store::Build {
                    target: "build".into(),
                    workspace: "api".into(),
                    inputs,
                    outputs,
                    duration_ms: 1234,
                    ..Default::default()
                },
            )
            .unwrap();

        // 2. Everything matches and the outputs are already in place.
        let decision = plan(&target, &env, &store).unwrap();
        assert_eq!(
            decision,
            Decision::Fresh {
                key: key.clone(),
                outputs: 1
            }
        );
        assert!(decision.is_reuse());

        // 3. The output was deleted, but the store still has it — restore.
        std::fs::remove_file(work.join("dist/app")).unwrap();
        let decision = plan(&target, &env, &store).unwrap();
        assert_eq!(
            decision,
            Decision::Hit {
                key: key.clone(),
                source: Source::Local,
                outputs: 1
            }
        );

        // …and restoring really does put it back.
        store.restore(&key, &work).unwrap();
        assert_eq!(
            std::fs::read_to_string(work.join("dist/app")).unwrap(),
            "compiled"
        );
        assert_eq!(
            plan(&target, &env, &store).unwrap(),
            Decision::Fresh {
                key: key.clone(),
                outputs: 1
            }
        );

        // 4. An input changed: a different key, and the miss names the file.
        write(&work, "src/main.rs", "fn main() { println!(); }");
        let decision = plan(&target, &env, &store).unwrap();
        assert_ne!(
            decision.key().unwrap(),
            key,
            "the key must follow the inputs"
        );
        match &decision {
            Decision::Rebuild {
                reason: Reason::InputsChanged { changed, total },
                ..
            } => {
                assert_eq!(total, &1);
                assert_eq!(changed, &vec!["src/main.rs".to_string()]);
            }
            other => panic!("expected an inputs-changed rebuild, got {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    /// A declared output that was hand-edited must not be served as current —
    /// that's the case where a cache quietly hands back the wrong thing.
    #[test]
    fn a_modified_output_is_restored_rather_than_trusted() {
        let root = scratch("modified");
        let work = root.join("api");
        std::fs::create_dir_all(&work).unwrap();
        write(&work, "src/main.rs", "fn main() {}");
        let store = store::Store::at(root.join("cache")).unwrap();

        let target = Target {
            name: "build".into(),
            workspace: "api".into(),
            dir: work.clone(),
            member: None,
            commands: vec!["make".into()],
            config: CacheConfig {
                enabled: Some(true),
                inputs: vec!["src/**/*.rs".into()],
                outputs: vec!["dist/**/*".into()],
                ..Default::default()
            },
            upstream: BTreeMap::new(),
        };
        let env = BTreeMap::new();
        let key = plan(&target, &env, &store)
            .unwrap()
            .key()
            .unwrap()
            .to_string();

        write(&work, "dist/app", "compiled");
        let inputs = hash_matching(&work, &target.config.inputs, &[]).unwrap();
        let outputs = hash_matching(&work, &target.config.outputs, &[]).unwrap();
        store
            .put(
                &key,
                &work,
                store::Build {
                    target: "build".into(),
                    workspace: "api".into(),
                    inputs,
                    outputs,
                    duration_ms: 1,
                    ..Default::default()
                },
            )
            .unwrap();

        // Somebody edits the generated file by hand.
        write(&work, "dist/app", "hand-edited, definitely not compiled");
        let decision = plan(&target, &env, &store).unwrap();
        assert!(
            !matches!(decision, Decision::Fresh { .. }),
            "an edited output must never read as up to date"
        );
        assert_eq!(
            decision,
            Decision::Hit {
                key: key.clone(),
                source: Source::Local,
                outputs: 1
            }
        );
        store.restore(&key, &work).unwrap();
        assert_eq!(
            std::fs::read_to_string(work.join("dist/app")).unwrap(),
            "compiled",
            "the restore must overwrite the tampered file"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// A build with no declared outputs has nothing a hit could give back, so
    /// it always runs rather than pretending to be cached.
    #[test]
    fn declaring_no_outputs_means_no_hits() {
        let root = scratch("nooutputs");
        let work = root.join("api");
        std::fs::create_dir_all(&work).unwrap();
        write(&work, "src/main.rs", "fn main() {}");
        let store = store::Store::at(root.join("cache")).unwrap();

        let target = Target {
            name: "build".into(),
            workspace: "api".into(),
            dir: work.clone(),
            member: None,
            commands: vec!["make".into()],
            config: CacheConfig {
                enabled: Some(true),
                inputs: vec!["src/**/*.rs".into()],
                outputs: vec![],
                ..Default::default()
            },
            upstream: BTreeMap::new(),
        };
        match plan(&target, &BTreeMap::new(), &store).unwrap() {
            Decision::Rebuild {
                reason: Reason::NoOutputs,
                ..
            } => {}
            other => panic!("expected a no-outputs rebuild, got {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn changed_inputs_names_additions_edits_and_removals() {
        let before = vec![
            FileHash {
                path: "a".into(),
                sha256: "1".into(),
                size: 1,
            },
            FileHash {
                path: "b".into(),
                sha256: "2".into(),
                size: 1,
            },
        ];
        let after = vec![
            FileHash {
                path: "a".into(),
                sha256: "9".into(),
                size: 1,
            },
            FileHash {
                path: "c".into(),
                sha256: "3".into(),
                size: 1,
            },
        ];
        assert_eq!(
            changed_inputs(&before, &after),
            vec![
                "a".to_string(),
                "b (gone)".to_string(),
                "c (new)".to_string()
            ]
        );
        assert_eq!(changed_inputs(&before, &before), Vec::<String>::new());
    }
}

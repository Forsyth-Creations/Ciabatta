//! Caching a running graph: consulting the cache before a step, and storing
//! what it produced afterwards.
//!
//! Everything about *deciding* lives in [`crate::cache`]; this is the part that
//! acts on the decision while a graph is executing. It exists as its own module
//! because the engine's job — drive a DAG, handle failures, recover — is
//! complicated enough without the cache threaded through it inline.
//!
//! The rule this module holds to: **the cache may make a build faster, never
//! different**. A cache that's down, damaged, or confused costs a rebuild. It
//! never fails a build, and it never lets a step be skipped whose outputs
//! aren't verifiably the ones that step produces.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::cache::graph::StepContext;
use crate::cache::store::{Build, Store};
use crate::cache::{CacheConfig, Decision, FileHash, Reason, Source};
use crate::config::CiabattaConfig;
use crate::remote_cache::client::Client;
use crate::run::RunStep;
use crate::workspace::Workspace;

/// The cache, for the duration of one run.
///
/// Built once at the start and threaded through the graph, because two things
/// have to persist across steps: the store handle, and the fingerprints each
/// finished step contributes to its dependents' keys.
pub struct Session {
    store: Store,
    workspace: Option<Workspace>,
    config: CiabattaConfig,
    root: PathBuf,
    /// Step name → fingerprint of what it produced. The third dependency.
    fingerprints: BTreeMap<String, String>,
    /// What each finished step produced, so a file rustc reports reading can
    /// be recognised as an upstream step's output rather than an undeclared
    /// input.
    produced: crate::cache::Produced,
    /// Step name → the name the cache knows it by ([`RunStep::cache_name`]),
    /// for every step seen so far.
    cache_names: HashMap<String, String>,
    /// Steps that ran without being able to say what they produced: they
    /// declare no `cache.outputs`, or they failed and were recovered around.
    ///
    /// Their fingerprint is the same empty value whatever they just did, so a
    /// dependent's key agreeing says nothing about whether what it consumes
    /// moved. Everything behind one of these reruns — see
    /// [`crate::cache::CacheConfig::accounts_for_its_outputs`].
    unaccounted: BTreeSet<String>,
    /// The remote cache servers this run reached and registered with, in the
    /// order a lookup tries them: the primary, then `cache.remote.backups` as
    /// written. Empty when there is no remote, or none could be reached.
    remotes: Vec<Remote>,
    /// Where restore progress goes, when anyone is listening.
    reporter: Option<Reporter>,
    /// Keys this run reused without asking the remote for them.
    ///
    /// The first time an entry is restored it is mirrored into the local store,
    /// and from then on every build is answered locally without a byte crossing
    /// the network. That is the point — but it means the shared cache stops
    /// hearing about the artifact everyone depends on, and its retention policy,
    /// which ages entries from last use, eventually evicts the most useful thing
    /// in it. So the uses it can't see are collected here and reported once,
    /// when the run finishes.
    reused_locally: Vec<String>,
    /// `--force`: treat every entry as missing, so each step runs. Results are
    /// still stored, so the run leaves the cache refreshed rather than cold.
    force: bool,
    /// What decisions since the tree last changed have learned about it.
    shared: Shared,
    /// What happened, for the summary at the end.
    pub stats: Stats,
    /// What the session decided about each step, and why — handed to the run
    /// view one step at a time through [`Session::take_report`].
    reports: HashMap<String, CacheReport>,
    /// The step whose report changed last, waiting to be taken.
    fresh_report: Option<String>,
    /// The configured remote cache as the run found it, connected or not, so a
    /// step's report can say whether the shared cache was even asked.
    remote_status: Option<RemoteStatus>,
}

/// Whether the shared cache was in play for this run.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct RemoteStatus {
    pub url: String,
    /// Registered with the server and usable. False means only the local
    /// cache was consulted, which is the first thing to know about a miss
    /// somebody expected the team's cache to answer.
    pub connected: bool,
    pub read_only: bool,
    /// Why it isn't connected, when it isn't.
    #[serde(default)]
    pub error: Option<String>,
    /// `url` is one of `cache.remote.backups`, because the primary (and any
    /// backup before it) couldn't be reached.
    #[serde(default)]
    #[serde(skip_serializing_if = "crate::format::is_false")]
    pub backup: bool,
    /// The configured servers this run couldn't reach, primary or backup.
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unreachable: Vec<String>,
}

/// Everything the cache knew about one step: what it decided, the entry it
/// used or compared against, and — when it rebuilt — what moved and what to do
/// about it.
///
/// Sent to the run view as the decision is made, so a node can show that it
/// was served from the cache (and from which), and so the inspector can answer
/// "why didn't this one hit?" from the run itself rather than from a dry run
/// that can only guess at it afterwards.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct CacheReport {
    /// `fresh` · `hit` · `rebuild` · `uncached`.
    pub outcome: String,
    /// `local` or `remote`, on a hit.
    #[serde(default)]
    pub source: Option<String>,
    /// The key this step was looked up under.
    #[serde(default)]
    pub key: Option<String>,
    /// The decision in one sentence.
    pub summary: String,
    /// Why it rebuilt, structured, when it did.
    #[serde(default)]
    pub reason: Option<Reason>,
    /// When the decision was made.
    pub decided_at: String,
    /// The entry that was reused, on a hit.
    #[serde(default)]
    pub entry: Option<EntryInfo>,
    /// The most recent build of this target, on a rebuild: what it was
    /// compared against.
    #[serde(default)]
    pub previous: Option<EntryInfo>,
    /// What moved since `previous`, without the line-by-line hunks — a run's
    /// view model is streamed whole on every change, so the full diff stays on
    /// the cache page.
    #[serde(default)]
    pub diff: Option<DiffSummary>,
    /// How many input files the key covered, and their total size.
    pub input_files: usize,
    pub input_bytes: u64,
    /// The variables folded into the key — names only; values can be secrets.
    #[serde(default)]
    pub env: Vec<String>,
    /// The steps this one keys on, and whether each could vouch for what it
    /// produced.
    #[serde(default)]
    pub upstream: Vec<UpstreamInfo>,
    /// The needed steps that forced this one to rebuild because they ran
    /// without accounting for their outputs.
    #[serde(default)]
    pub blocked_by: Vec<String>,
    /// Build time this hit didn't spend.
    #[serde(default)]
    pub saved_ms: u64,
    /// The shared cache, as this run found it.
    #[serde(default)]
    pub remote: Option<RemoteStatus>,
    /// What was stored after the step ran, when it was.
    #[serde(default)]
    pub stored: Option<StoredInfo>,
    /// What to change so this step can be reused next time. Every entry names
    /// something to go and do — "cache miss" on its own has never helped
    /// anybody.
    #[serde(default)]
    pub hints: Vec<String>,
    /// Files its inputs match that an output pattern also covers: dropped
    /// from the key, and worth fixing in the config.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs_in_inputs: Vec<String>,
    /// Paths its inputs match that a policy left out, at most
    /// [`EXCLUDED_IN_REPORT`] of them — the inspector fetches the whole list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_inputs: Vec<crate::cache::ExcludedInput>,
    /// How many paths were left out in all, when more than are listed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub excluded_total: usize,
}

/// How many left-out paths a report carries. The report is streamed whole to
/// every viewer on every change; the full list is a click away.
const EXCLUDED_IN_REPORT: usize = 50;

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// A cache entry, as much of it as the run view needs.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct EntryInfo {
    pub key: String,
    pub created_at: String,
    #[serde(default)]
    pub last_used_at: Option<String>,
    pub size: u64,
    pub outputs: usize,
    pub duration_ms: u64,
}

impl From<&crate::cache::store::Entry> for EntryInfo {
    fn from(entry: &crate::cache::store::Entry) -> Self {
        EntryInfo {
            key: entry.key.clone(),
            created_at: entry.created_at.clone(),
            last_used_at: entry.last_used_at.clone(),
            size: entry.size,
            outputs: entry.outputs.len(),
            duration_ms: entry.duration_ms,
        }
    }
}

/// One upstream step, as this step's key saw it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct UpstreamInfo {
    pub step: String,
    /// The first characters of its output fingerprint, or `None` when it
    /// contributed none (skipped, or not yet recorded).
    #[serde(default)]
    pub fingerprint: Option<String>,
    /// Whether it ran without being able to say what it produced.
    pub unaccounted: bool,
}

/// A [`Diff`](crate::cache::diff::Diff) with the contents taken out.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DiffSummary {
    pub files: Vec<FileChange>,
    /// How many files changed in all, when `files` was capped.
    pub files_total: usize,
    pub env: Vec<String>,
    pub upstream: Vec<String>,
    pub summary: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct FileChange {
    pub path: String,
    /// `added` · `removed` · `modified`.
    pub kind: String,
    pub additions: usize,
    pub deletions: usize,
}

/// What a step that ran left in the cache.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct StoredInfo {
    pub at: String,
    pub size: u64,
    pub outputs: usize,
    /// Whether it was published to the shared cache: `None` when there is no
    /// writable one to publish to.
    #[serde(default)]
    pub uploaded: Option<bool>,
    /// Why nothing was stored, when nothing was.
    #[serde(default)]
    pub skipped: Option<String>,
}

/// How many changed files a report lists before it summarizes.
const REPORT_FILES: usize = 25;

impl DiffSummary {
    fn of(diff: &crate::cache::diff::Diff) -> Self {
        let kind = |k: &crate::cache::diff::ChangeKind| {
            match k {
                crate::cache::diff::ChangeKind::Added => "added",
                crate::cache::diff::ChangeKind::Removed => "removed",
                crate::cache::diff::ChangeKind::Modified => "modified",
            }
            .to_string()
        };
        DiffSummary {
            files: diff
                .files
                .iter()
                .take(REPORT_FILES)
                .map(|f| FileChange {
                    path: f.path.clone(),
                    kind: kind(&f.kind),
                    additions: f.additions,
                    deletions: f.deletions,
                })
                .collect(),
            files_total: diff.files.len(),
            env: diff.env.iter().map(|e| e.name.clone()).collect(),
            upstream: diff.upstream.iter().map(|u| u.step.clone()).collect(),
            summary: diff.summary(),
        }
    }
}

/// A configured remote cache, once its project identity has been resolved.
/// A step whose outputs are coming down from the remote cache, as the run view
/// shows it while it happens.
///
/// Before this, the lookup and the whole download ran inside the cache
/// decision with nothing sent until both were done, so a step restoring a
/// large artifact sat at "not started yet" for as long as the transfer took —
/// indistinguishable from a run that had hung.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Restoring {
    /// `checking` while the server is asked whether it has the entry,
    /// `downloading` once it has said yes.
    pub phase: String,
    /// The server, as configured.
    pub server: String,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    /// The file on its way down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
}

/// Where a session sends [`Restoring`] updates: the run's progress channel,
/// and the workflow name its updates are filed under.
struct Reporter {
    tx: tokio::sync::mpsc::Sender<crate::runner::ProgressUpdate>,
    workflow: String,
}

struct Remote {
    client: Client,
    project: String,
    read_only: bool,
}

impl Remote {
    /// Still worth asking: not found to be down since the run connected.
    fn live(&self) -> bool {
        !crate::remote_cache::reach::is_down(self.client.base())
    }
}

/// What the cache did over a run.
#[derive(Debug, Default, Clone)]
pub struct Stats {
    pub fresh: usize,
    pub restored: usize,
    pub rebuilt: usize,
    pub uncached: usize,
    /// Build time not spent, from what the reused entries cost when they ran.
    pub saved_ms: u64,
}

impl Stats {
    /// How many steps were reused.
    pub fn reused(&self) -> usize {
        self.fresh + self.restored
    }

    /// The one-line summary printed at the end of a run, or `None` when nothing
    /// was cached and there is nothing to say.
    pub fn summary(&self) -> Option<String> {
        if self.reused() == 0 && self.rebuilt == 0 {
            return None;
        }
        let mut line = format!("cache: {} reused, {} built", self.reused(), self.rebuilt);
        if self.saved_ms > 0 {
            line.push_str(&format!(
                " — about {} not spent",
                crate::cache::cli::humanize_ms(self.saved_ms)
            ));
        }
        Some(line)
    }
}

/// What the session decided to do about one step.
pub enum Action {
    /// Skip it — the outputs are already correct, or were restored.
    Skip {
        /// What to tell the user.
        note: String,
    },
    /// Run it.
    ///
    /// The token carries what's needed to store the result afterwards; it's
    /// boxed because it's much the larger variant, and `Skip` is the one this
    /// exists to make common.
    Run {
        /// Why the cache didn't reuse this step, when that's worth saying —
        /// which it is when the step's own key was fine and it is running
        /// because something it needs reran.
        note: Option<String>,
        token: Box<Pending>,
    },
}

/// A step that's about to run, holding what its entry will need.
pub struct Pending {
    key: Option<String>,
    dir: PathBuf,
    config: CacheConfig,
    workspace: String,
    inputs: Vec<FileHash>,
    env: BTreeMap<String, String>,
    upstream: BTreeMap<String, String>,
}

/// How long decisions may go on sharing what they learned about the tree. A
/// run with nothing to build is over well within it; one held up on a person
/// starts afresh afterwards.
const SHARED_FOR: std::time::Duration = std::time::Duration::from_secs(5);

/// What the run's decisions know about the tree so far, and since when.
type Shared = Option<(std::time::Instant, crate::cache::scope::Remembered)>;

impl Session {
    /// Open the cache for a run rooted at `root`.
    ///
    /// Never fails: a cache that can't be opened is a cache that isn't used.
    /// Refusing to run a build because its optional cache directory wasn't
    /// writable would be exactly the wrong trade.
    pub fn open(root: &Path, config: &CiabattaConfig) -> Option<Session> {
        let store = match Store::for_project(root) {
            Ok(store) => store,
            Err(e) => {
                tracing::warn!("caching is off for this run: {e:#}");
                return None;
            }
        };

        Some(Session {
            store,
            // A run started inside one package still needs its siblings' cache
            // settings, since a compiled workflow graph spans them.
            workspace: Workspace::discover(root).ok(),
            config: config.clone(),
            root: root.to_path_buf(),
            fingerprints: BTreeMap::new(),
            produced: Default::default(),
            cache_names: HashMap::new(),
            unaccounted: BTreeSet::new(),
            remotes: Vec::new(),
            reporter: None,
            reused_locally: Vec::new(),
            force: false,
            shared: None,
            stats: Stats::default(),
            reports: HashMap::new(),
            fresh_report: None,
            remote_status: None,
        })
    }

    /// Forget what decisions so far learned about the tree, because a step has
    /// just finished changing it, or somebody editing a file has. Call it
    /// whenever a step ends, however it ended.
    ///
    /// Until then they share it: what git ignores, where the sub-workspaces
    /// are, what cargo resolves to. Working those out again for each step was
    /// nearly all the time a run with nothing to build took. A step still
    /// running doesn't matter, because one that needs what it writes isn't
    /// decided until it has ended.
    pub fn tree_changed(&mut self) {
        self.shared = None;
    }

    /// Run every step regardless of what the cache holds (`--force`).
    ///
    /// Only lookups are skipped. What each step produces is still stored, so a
    /// forced run is also how to replace entries you no longer trust.
    pub fn force(&mut self) {
        self.force = true;
    }

    /// Resolve this project's identity on its configured remote cache servers,
    /// if it has any.
    ///
    /// Best-effort and done once, up front: a server that's unreachable is
    /// reported here, at the start of the run, as a warning rather than as a
    /// surprise on every step. Reachability comes from
    /// [`crate::remote_cache::reach`] — every server probed at once, twice at
    /// most, within two seconds — so a cache that is down costs the run no more
    /// than that, and usually nothing: the version check already asked.
    pub async fn connect_remote(&mut self) {
        let Some(remote) = self.config.cache.as_ref().and_then(|c| c.remote()).cloned() else {
            self.warn_about_ignored_remotes();
            return;
        };
        let servers = remote.servers();

        self.remote_status = Some(RemoteStatus {
            url: remote.url.clone(),
            connected: false,
            read_only: remote.read_only,
            error: None,
            backup: false,
            unreachable: Vec::new(),
        });

        let probes: Vec<(String, bool)> = servers
            .iter()
            .map(|s| (s.url.clone(), s.tls_verify))
            .collect();
        // The clients the probes reached each server with, so registering
        // reuses their connections instead of looking the name up again.
        let answers = crate::remote_cache::reach::connect_all(&probes).await;

        let name = remote
            .name
            .clone()
            .or_else(|| self.config.workspace.as_ref().and_then(|w| w.name.clone()))
            .or_else(|| {
                self.root
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
            })
            .unwrap_or_else(|| "project".to_string());

        // One id on every server. The configured one when there is one; else
        // whatever the first server to answer assigns, which the rest adopt.
        let mut project = remote.project.clone();
        let mut unreachable = Vec::new();
        let mut first_error = None;
        for (server, answer) in servers.iter().zip(answers) {
            let role = if server.backup { "backup " } else { "" };
            let registered = match answer {
                Err(why) => Err(why),
                Ok(client) => match client.register(&name, project.as_deref()).await {
                    Ok(found) => Ok((client, found.id)),
                    Err(e) => Err(format!("{e:#}")),
                },
            };
            match registered {
                Ok((client, id)) => {
                    if project.is_none() {
                        project = Some(id.clone());
                    } else if project.as_deref() != Some(id.as_str()) {
                        // A server from before backups adopted ids mints its
                        // own; it works, under a different id, until upgraded.
                        crate::tui::warn(format!(
                            "the {role}remote cache at {} knows this project as {id}, not {}; \
                             upgrade it so every server shares one id",
                            client.base(),
                            project.as_deref().unwrap_or_default(),
                        ));
                    }
                    self.remotes.push(Remote {
                        client,
                        project: id,
                        read_only: server.read_only,
                    });
                }
                Err(why) => {
                    crate::tui::warn(format!(
                        "the {role}remote cache at {} isn't reachable ({why})",
                        crate::remote_cache::client::normalize(&server.url)
                    ));
                    first_error.get_or_insert(why);
                    unreachable.push(crate::remote_cache::client::normalize(&server.url));
                }
            }
        }

        // The server assigned an id and the config doesn't have it yet. Write
        // it back so every other checkout resolves to the same project instead
        // of registering a new one.
        if let Some(id) = project.as_deref()
            && remote.project.is_none()
            && !self.remotes.is_empty()
            && let Err(e) = record_project_id(&self.root, id)
        {
            crate::tui::note(format!(
                "note: couldn't record the remote cache project id ({e:#}); \
                 add `project: {id}` under cache.remote by hand"
            ));
        }

        let status = self.remote_status.as_mut().expect("set above");
        status.unreachable = unreachable;
        match self.remotes.first() {
            Some(first) => {
                status.connected = true;
                status.backup =
                    first.client.base() != crate::remote_cache::client::normalize(&remote.url);
                status.url = first.client.base().to_string();
                status.read_only = first.read_only;
                if status.backup {
                    crate::tui::warn(format!(
                        "using the backup remote cache at {}",
                        first.client.base()
                    ));
                }
            }
            None => {
                crate::tui::warn("building with the local cache only");
                self.remote_failed(first_error.unwrap_or_default());
            }
        }
    }

    /// Send restore progress for the steps of `workflow` to `tx` — the run's
    /// own progress channel, so viewers see a download as it happens.
    pub fn report_to(
        &mut self,
        tx: tokio::sync::mpsc::Sender<crate::runner::ProgressUpdate>,
        workflow: &str,
    ) {
        self.reporter = Some(Reporter {
            tx,
            workflow: workflow.to_string(),
        });
    }

    /// Decide what to do about `step`, restoring its outputs when it can.
    pub async fn before(
        &mut self,
        step: &RunStep,
        env: &HashMap<String, String>,
    ) -> Result<Action> {
        let context = self.context();
        let config = context.cache_config(step);
        let dir = context.dir(step);
        let member = context.member(step);
        let workspace = context.workspace(step);

        self.cache_names
            .insert(step.name.clone(), step.cache_name().to_string());
        // Keyed by what each upstream step is called in the cache, not on this
        // graph: the same edge compiled into another workflow's graph has to
        // produce the same key.
        let upstream: BTreeMap<String, String> = step
            .needs
            .iter()
            .filter_map(|need| {
                self.fingerprints.get(need).map(|hash| {
                    let name = self.cache_names.get(need).unwrap_or(need);
                    (name.clone(), hash.clone())
                })
            })
            .collect();

        // What this step needs that ran without accounting for its outputs.
        // Computed the same way `dry-run` computes it, so the two agree.
        let reran = crate::cache::graph::reran_upstream(&step.needs, &self.unaccounted);

        if let Some(why) = config.why_disabled() {
            self.stats.uncached += 1;
            let mut report = self.report_base("uncached", why.to_string(), &step.needs, &upstream);
            report.hints = uncached_hints(&config);
            self.file_report(&step.name, report);
            // It runs regardless, and it has nothing to hash afterwards unless
            // it declared outputs — in which case `after` still records them.
            self.note_accountability(&step.name, &config);
            return Ok(Action::Run {
                note: None,
                token: Box::new(Pending {
                    key: None,
                    dir,
                    config,
                    workspace,
                    inputs: Vec::new(),
                    env: BTreeMap::new(),
                    upstream,
                }),
            });
        }

        // The step's own `env:` values are layered on when its command runs;
        // they have to be here too, or a variable declared by value would key
        // on its name alone.
        let env_map: BTreeMap<String, String> = crate::cache::graph::with_step_values(
            step,
            &env.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        );
        // A `cache.cargo.profile` variable is read from what the step runs
        // with, so the outputs looked for are the ones it builds.
        let config = config.with_values(&env_map);
        let target = crate::cache::Target {
            name: step.cache_name().to_string(),
            workspace: workspace.clone(),
            dir: dir.clone(),
            member: member.clone(),
            commands: crate::cache::graph::commands_of(step),
            config: config.clone(),
            upstream: upstream.clone(),
        };

        // Deciding and then reporting both read the inputs, the cargo closure
        // and the checkout's ignore rules; nothing changes the inputs between
        // the two (a remote hit restores outputs, which never are), so they
        // share what they learn. See `crate::cache::scope`.
        //
        // And with the other decisions since a step last ended: see
        // `Self::tree_changed`. Taken out of `self` here, and put back unless
        // this step's outputs are restored, which changes the tree too.
        let shared = self
            .shared
            .take()
            .filter(|(since, _)| since.elapsed() < SHARED_FOR);
        let was_shared = shared.is_some();
        let (mut since, mut remembered) =
            shared.unwrap_or_else(|| (std::time::Instant::now(), Default::default()));
        let mut decision =
            blocking(|| remembered.run(|| crate::cache::plan(&target, &env_map, &self.store)))?;
        // A step that is going to run reads the files as they are now, and its
        // result is stored under this key. Hashes from a few seconds ago could
        // file it under contents it was never built from.
        if was_shared && !decision.is_reuse() {
            since = std::time::Instant::now();
            remembered = Default::default();
            decision =
                blocking(|| remembered.run(|| crate::cache::plan(&target, &env_map, &self.store)))?;
        }

        // A step behind one that ran unaccounted has to run as well: its key
        // matching only means the key cannot see what happened upstream. This
        // is checked before the cache is consulted at all, so a remote entry
        // can't reintroduce what the local decision just withdrew.
        if !reran.is_empty()
            && decision.is_reuse()
            && let Some(key) = decision.key().map(str::to_string)
        {
            decision = Decision::Rebuild {
                key,
                reason: Reason::UpstreamReran {
                    steps: reran.clone(),
                },
            };
        }

        // Forced: whatever the store says, this step runs. Decided before the
        // remote is asked, so a shared entry can't hand back what was refused.
        if self.force
            && decision.is_reuse()
            && let Some(key) = decision.key().map(str::to_string)
        {
            decision = Decision::Rebuild {
                key,
                reason: Reason::Forced,
            };
        }

        // Nothing local. Before rebuilding, ask the shared cache — somebody
        // else may already have built exactly this. Not for a step with no
        // outputs, though: there is nothing a remote entry could restore, and
        // asking anyway only filled the server's stats with misses nobody can
        // do anything about.
        if reran.is_empty()
            && !self.force
            && let Decision::Rebuild { key, reason } = &decision
            && !matches!(reason, Reason::NoOutputs)
            && self.remotes.iter().any(Remote::live)
        {
            let key = key.clone();
            let send = |progress: Restoring| {
                if let Some(reporter) = &self.reporter {
                    // Never wait on a viewer: a full channel drops a progress
                    // frame, and the next one says the same thing, further on.
                    let _ = reporter
                        .tx
                        .try_send(crate::runner::ProgressUpdate::StepRestoring {
                            workflow: reporter.workflow.clone(),
                            step: step.name.clone(),
                            progress,
                        });
                }
            };
            // The first server that is up, falling over to the next only if it
            // goes down while being asked. A miss is a miss everywhere: the
            // servers keep each other in step (`peers:` in their config), so
            // asking the backups as well would only double every miss.
            let mut restored = None;
            for remote in &self.remotes {
                if !remote.live() {
                    continue;
                }
                let server = remote.client.base().to_string();
                send(Restoring {
                    phase: "checking".to_string(),
                    server: server.clone(),
                    ..Default::default()
                });
                // A frame per chunk would be thousands for one large file, and
                // every frame is the whole run state to every viewer. A file
                // starting or finishing always goes through; bytes in between at
                // most a few times a second.
                let mut last = std::time::Instant::now();
                let mut last_file: Option<usize> = None;
                let mut on_progress = |p: crate::remote_cache::client::DownloadProgress<'_>| {
                    let boundary = last_file != Some(p.files_done) || p.current.is_none();
                    if !boundary && last.elapsed() < std::time::Duration::from_millis(250) {
                        return;
                    }
                    last = std::time::Instant::now();
                    last_file = Some(p.files_done);
                    send(Restoring {
                        phase: "downloading".to_string(),
                        server: server.clone(),
                        files_done: p.files_done,
                        files_total: p.files_total,
                        bytes_done: p.bytes_done,
                        bytes_total: p.bytes_total,
                        current: p.current.map(str::to_string),
                    });
                };
                let _timing = crate::diagnostics::detail("ask the remote cache");
                match crate::remote_cache::client::try_restore(
                    &remote.client,
                    &remote.project,
                    &key,
                    Some(&step.name),
                    &dir,
                    &mut on_progress,
                )
                .await
                {
                    Some(entry) => {
                        restored = Some(entry);
                        break;
                    }
                    // Asked and missed, rather than gone down while asking.
                    None if remote.live() => break,
                    None => {}
                }
            }
            if let Some(entry) = restored {
                // Mirror it locally so the next run doesn't cross the network,
                // and so the entry's inputs are there to diff against.
                //
                // Under *this* store's names. The server keeps the entry under
                // a project-scoped key, with the project id as its workspace,
                // and a copy written as received lands under a filename no
                // local lookup ever asks for — so the next run missed locally,
                // went back to the network, and its misses had no previous
                // build to diff against.
                let mut entry = entry;
                entry.key = key.clone();
                entry.workspace = workspace.clone();
                let _ = self.store.write_manifest(&entry);
                decision = Decision::Hit {
                    key,
                    source: Source::Remote,
                    outputs: entry.outputs.len(),
                };
            }
        }

        let (inputs, outputs_in_inputs, excluded) = blocking(|| {
            remembered.run(|| {
                (
                    config.hash_inputs(&dir, member.as_deref()),
                    // Best-effort: a listing that fails costs a warning, not
                    // the decision.
                    config
                        .outputs_in_inputs(&dir, member.as_deref())
                        .unwrap_or_default(),
                    config
                        .excluded_inputs(&dir, member.as_deref())
                        .unwrap_or_default(),
                )
            })
        });
        let inputs = inputs?;
        let env_declared = crate::cache::graph::declared_env(&config, &env_map);

        // What the run view's file list reads, for a step still building or
        // one that never stores an entry. Best-effort: it's a debugging aid.
        if let Some(key) = decision.key() {
            let inspection = crate::cache::store::Inspection {
                key: key.to_string(),
                target: step.cache_name().to_string(),
                workspace: workspace.clone(),
                decided_at: crate::cache::store::now(),
                inputs: inputs.clone(),
                env: env_declared.keys().cloned().collect(),
                upstream: upstream.clone(),
                dir: dir.clone(),
                output_patterns: config.outputs.clone(),
                excluded: excluded.clone(),
            };
            if let Err(e) = self.store.write_inspection(&inspection) {
                tracing::debug!("couldn't record what {} was keyed on: {e:#}", step.name);
            }
        }

        let mut report = self.report_base(
            match &decision {
                Decision::Fresh { .. } => "fresh",
                Decision::Hit { .. } => "hit",
                Decision::Rebuild { .. } => "rebuild",
                Decision::Uncached { .. } => "uncached",
            },
            decision.describe(),
            &step.needs,
            &upstream,
        );
        report.key = decision.key().map(str::to_string);
        report.input_files = inputs.len();
        report.input_bytes = inputs.iter().map(|f| f.size).sum();
        report.env = env_declared.keys().cloned().collect();
        report.blocked_by = reran.clone();
        match &decision {
            Decision::Fresh { key, .. } | Decision::Hit { key, .. } => {
                if let Decision::Hit { source, .. } = &decision {
                    report.source = Some(
                        match source {
                            Source::Local => "local",
                            Source::Remote => "remote",
                        }
                        .to_string(),
                    );
                }
                if let Ok(Some(entry)) = self.store.get(key) {
                    report.saved_ms = entry.duration_ms;
                    report.entry = Some(EntryInfo::from(&entry));
                }
            }
            Decision::Rebuild { reason, .. } => {
                report.reason = Some(reason.clone());
                report.previous = self
                    .store
                    .latest_for(&workspace, step.cache_name())
                    .ok()
                    .flatten()
                    .map(|e| EntryInfo::from(&e));
                // The same comparison `dry-run` shows, made against the tree
                // as it is at the moment the decision was taken.
                let diff = self
                    .store
                    .explain(
                        &workspace,
                        step.cache_name(),
                        &dir,
                        &inputs,
                        &env_declared,
                        &upstream,
                    )
                    .ok()
                    .flatten()
                    .filter(|d| !d.is_empty());
                report.hints = rebuild_hints(
                    reason,
                    &config,
                    diff.as_ref(),
                    report.previous.is_some(),
                    &reran,
                    self.remote_status.as_ref(),
                );
                report.diff = diff.as_ref().map(DiffSummary::of);
            }
            Decision::Uncached { .. } => {
                // Its inputs resolved to no file. Say which rule took the
                // ones they matched, or that they matched none.
                report.hints.push(if excluded.is_empty() {
                    "Its `cache.inputs` match no files. Every cache path is relative to the \
                     workspace root, so a package's `src/**` is written \
                     `packages/<name>/src/**`; `ciabatta why <step>` names each glob that \
                     matches nothing."
                        .to_string()
                } else {
                    format!(
                        "Everything its `cache.inputs` match is left out — {}. Narrow the rule \
                         that took a file the build reads, or list that file in `inputs` \
                         another way.",
                        crate::cache::describe_excluded(&excluded)
                    )
                });
            }
        }
        report.excluded_total = excluded.len();
        report.excluded_inputs = excluded;
        report.excluded_inputs.truncate(EXCLUDED_IN_REPORT);
        report.outputs_in_inputs = outputs_in_inputs;
        if !report.outputs_in_inputs.is_empty() {
            report.hints.insert(
                0,
                crate::cache::describe_outputs_in_inputs(&report.outputs_in_inputs),
            );
        }
        self.file_report(&step.name, report);
        if !matches!(decision, Decision::Hit { .. }) {
            self.shared = Some((since, remembered));
        }

        match decision {
            Decision::Fresh { key, outputs } => {
                self.stats.fresh += 1;
                self.keep_alive(&key);
                self.record_saved(&key);
                self.remember(step, &key, &dir, &config)?;
                Ok(Action::Skip {
                    note: if outputs == 0 && config.writes_nothing() {
                        "up to date (it passed with these exact inputs, and writes nothing)"
                            .to_string()
                    } else {
                        format!("up to date ({outputs} output file(s) already correct)")
                    },
                })
            }
            Decision::Hit { key, source, .. } => {
                // A local hit still has to be restored; a remote one already was
                // — and a remote one told the server it was wanted on the way
                // past, so only the local case needs reporting.
                if source == Source::Local {
                    let _timing = crate::diagnostics::detail("restore outputs");
                    self.store.restore(&key, &dir)?;
                    self.keep_alive(&key);
                }
                self.stats.restored += 1;
                self.record_saved(&key);
                self.remember(step, &key, &dir, &config)?;
                Ok(Action::Skip {
                    note: format!("restored from {}", source.label()),
                })
            }
            // `Uncached` can't reach here — a disabled config short-circuits
            // at the top of this function, before a key is ever computed.
            Decision::Rebuild { key, reason } => {
                self.stats.rebuilt += 1;
                // Only the upstream case is worth a line: every other reason a
                // step rebuilds is about the step itself, and `dry-run` is
                // where anyone goes to read those.
                let note = matches!(reason, Reason::UpstreamReran { .. })
                    .then(|| format!("running because {}", reason.describe()));
                self.note_accountability(&step.name, &config);
                Ok(Action::Run {
                    note,
                    token: Box::new(Pending {
                        key: Some(key),
                        dir,
                        config,
                        workspace,
                        inputs,
                        env: env_declared,
                        upstream,
                    }),
                })
            }
            Decision::Uncached { .. } => {
                self.stats.uncached += 1;
                self.note_accountability(&step.name, &config);
                Ok(Action::Run {
                    note: None,
                    token: Box::new(Pending {
                        key: None,
                        dir,
                        config,
                        workspace,
                        inputs,
                        env: env_declared,
                        upstream,
                    }),
                })
            }
        }
    }

    /// Store what a finished step produced.
    ///
    /// Best-effort throughout: a step that built successfully must be reported
    /// as successful even if the cache couldn't keep a copy of it.
    pub async fn after(&mut self, step: &RunStep, pending: Box<Pending>, duration_ms: u64) {
        let Pending {
            key,
            dir,
            config,
            workspace,
            inputs,
            env,
            upstream,
        } = *pending;
        self.tree_changed();

        // The step has finished, so nothing moves under what follows: hashing
        // its outputs and checking what rustc and its build scripts read all
        // share one memory of the cargo closure and the checkout.
        let mut remembered = crate::cache::scope::Remembered::default();
        let outputs = match blocking(|| remembered.run(|| config.hash_outputs(&dir))) {
            Ok(outputs) => outputs,
            Err(e) => {
                crate::tui::note(format!(
                    "note: couldn't collect {}'s outputs to cache ({e:#})",
                    step.name
                ));
                // Nothing was recorded about what it produced, so its
                // dependents have nothing to check: they rerun behind it.
                self.unaccounted.insert(step.name.clone());
                self.stored(
                    &step.name,
                    StoredInfo {
                        at: crate::cache::store::now(),
                        skipped: Some(format!("its outputs couldn't be collected ({e:#})")),
                        ..Default::default()
                    },
                );
                return;
            }
        };

        self.produced.record(&step.name, &step.needs, &outputs);

        // The compiler's own account of what it read, checked against what the
        // step declared — the moment it's freshest, and worth a line in the log
        // because it is the stale hit of six weeks from now, caught today.
        let upstream_outputs = self.produced.upstream_of(&step.needs);
        let (undeclared_reads, undeclared_env) = blocking(|| {
            remembered.run(|| {
                let reads = match config.cargo.is_some() {
                    true => config
                        .undeclared_reads(&dir, config.home.as_deref(), &upstream_outputs)
                        .unwrap_or_default(),
                    false => Vec::new(),
                };
                (reads, config.undeclared_build_env(&dir).unwrap_or_default())
            })
        });
        drop(remembered);
        if !undeclared_reads.is_empty() {
            let undeclared = undeclared_reads;
            crate::tui::note(format!(
                "warning: rustc reports {} reading {} file(s) outside its cache inputs — \
                 changing them won't rebuild it: {}",
                step.name,
                undeclared.len(),
                undeclared.join(", "),
            ));
        }

        // The same for what its build scripts read from the environment.
        if !undeclared_env.is_empty() {
            let undeclared = undeclared_env;
            crate::tui::note(format!(
                "warning: a build script of {} asks to be rerun when {} changes, but the \
                 cache doesn't key on it — list it in the workflow's `env:`",
                step.name,
                undeclared.join(", "),
            ));
        }

        // Whatever it produced is what its dependents key against, cached or not.
        self.fingerprints
            .insert(step.name.clone(), crate::cache::fingerprint(&outputs));

        let Some(key) = key else { return };
        // Nothing to keep — unless it said it writes nothing, in which case an
        // entry with no files *is* the result: "this passed with these inputs".
        if outputs.is_empty() && !config.writes_nothing() {
            self.stored(
                &step.name,
                StoredInfo {
                    at: crate::cache::store::now(),
                    skipped: Some(if config.outputs.is_empty() {
                        "no `cache.outputs` are declared, so there was nothing to store".to_string()
                    } else {
                        format!(
                            "its `cache.outputs` ({}) matched no files after it ran",
                            config.outputs.join(", ")
                        )
                    }),
                    ..Default::default()
                },
            );
            return;
        }

        let build = Build {
            target: step.cache_name().to_string(),
            workspace,
            inputs,
            outputs,
            env,
            upstream,
            duration_ms,
        };

        let entry = match blocking(|| self.store.put(&key, &dir, build)) {
            Ok(entry) => entry,
            Err(e) => {
                crate::tui::note(format!("note: couldn't cache {} ({e:#})", step.name));
                self.stored(
                    &step.name,
                    StoredInfo {
                        at: crate::cache::store::now(),
                        skipped: Some(format!("the local store refused it ({e:#})")),
                        ..Default::default()
                    },
                );
                return;
            }
        };

        // To the first server that is up and takes writes; its peers pull it
        // from there. The next one is tried only if that one went down
        // mid-upload — a refusal from a server that answered is final.
        let mut uploaded = None;
        for remote in self.remotes.iter().filter(|r| !r.read_only) {
            if !remote.live() {
                continue;
            }
            let _timing = crate::diagnostics::detail("upload to the remote cache");
            let landed = crate::remote_cache::client::try_upload(
                &remote.client,
                &remote.project,
                &key,
                &entry,
                &dir,
            )
            .await;
            uploaded = Some(landed);
            if landed || remote.live() {
                break;
            }
        }
        self.stored(
            &step.name,
            StoredInfo {
                at: entry.created_at.clone(),
                size: entry.size,
                outputs: entry.outputs.len(),
                uploaded,
                skipped: None,
            },
        );
    }

    /// Note that an entry was used, for the end-of-run report to the server.
    fn keep_alive(&mut self, key: &str) {
        // Only worth collecting when there's a server to tell. A step reused
        // twice in one graph is one use as far as retention is concerned.
        if !self.remotes.is_empty() && !self.reused_locally.iter().any(|k| k == key) {
            self.reused_locally.push(key.to_string());
        }
    }

    /// Tell the remote cache which of its entries this run relied on.
    ///
    /// Called once, after the graph finishes, so a two-hundred-step build sends
    /// one request rather than two hundred. Entirely best-effort: the build has
    /// already succeeded, and nothing here is worth reporting to whoever ran it.
    pub async fn finish(&mut self) {
        if self.reused_locally.is_empty() {
            return;
        }
        // One server is enough: the servers share last-use times with their
        // peers, so the others age the same entries from the same moment.
        if let Some(remote) = self.remotes.iter().find(|r| r.live()) {
            crate::remote_cache::client::try_touch(
                &remote.client,
                &remote.project,
                &self.reused_locally,
            )
            .await;
        }
        self.reused_locally.clear();
    }

    /// Point out a `cache.remote` declared on a sub-workspace, which does
    /// nothing.
    ///
    /// The remote is a property of the *project*: the server assigns one id
    /// per project, and one id is what makes every checkout and CI runner
    /// resolve to the same cache. So it's read from the monorepo root, and a
    /// member that declares its own is config that will never be used. Silently
    /// ignoring it would leave somebody wondering why their cache is empty.
    fn warn_about_ignored_remotes(&self) {
        let Some(workspace) = &self.workspace else {
            return;
        };

        let stray: Vec<&str> = workspace
            .members
            .iter()
            .filter(|member| {
                member
                    .config
                    .cache
                    .as_ref()
                    .is_some_and(|c| c.remote().is_some())
            })
            .map(|member| member.name.as_str())
            .collect();

        if stray.is_empty() {
            return;
        }
        crate::tui::note(format!(
            "note: {} declares `cache.remote`, but the remote cache is configured \
             per project, not per sub-workspace. Move it to {}'s config \
             (`ciabatta cache init --remote <URL>` at the repository root).",
            stray.join(", "),
            workspace
                .root
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| workspace.root.display().to_string()),
        ));
    }

    /// Note that a step which is about to run can't say what it produced, so
    /// its dependents can't be reused on an unchanged key.
    fn note_accountability(&mut self, name: &str, config: &CacheConfig) {
        if !config.accounts_for_its_outputs() {
            self.unaccounted.insert(name.to_string());
        }
    }

    /// Record that a step ran and left no result the cache can account for —
    /// it failed, or a recovery node ran in its place. What it did to the tree
    /// is unknown, so everything downstream of it reruns.
    pub fn mark_unaccounted(&mut self, name: &str) {
        self.unaccounted.insert(name.to_string());
    }

    /// Record what a reused step's outputs fingerprint to, so its dependents
    /// key correctly.
    ///
    /// From the *entry*, not from the disk. The entry's outputs are exactly
    /// what the step produced when it was built — what its dependents were
    /// keyed against then, and what `dry-run` predicts with now. Re-hashing
    /// the output globs instead picked up anything else lying under them (a
    /// stale file from another branch, a second build's artifacts), changed
    /// the fingerprint, and so changed every dependent's key: a reused step
    /// that quietly stopped everything behind it from being reused, while the
    /// dry run promised they would be.
    fn remember(
        &mut self,
        step: &RunStep,
        key: &str,
        dir: &Path,
        config: &CacheConfig,
    ) -> Result<()> {
        let name = step.name.as_str();
        let outputs = match self.store.get(key)? {
            Some(entry) => entry.outputs,
            // Only when the manifest has gone between the decision and here.
            None => config.hash_outputs(dir)?,
        };
        self.fingerprints
            .insert(name.to_string(), crate::cache::fingerprint(&outputs));
        self.produced.record(name, &step.needs, &outputs);
        Ok(())
    }

    /// Note that the configured remote couldn't be used, and why.
    fn remote_failed(&mut self, error: String) {
        if let Some(status) = self.remote_status.as_mut() {
            status.connected = false;
            status.error = Some(error);
        }
    }

    /// The parts of a report every decision shares.
    fn report_base(
        &self,
        outcome: &str,
        summary: String,
        needs: &[String],
        upstream: &BTreeMap<String, String>,
    ) -> CacheReport {
        CacheReport {
            outcome: outcome.to_string(),
            summary,
            decided_at: crate::cache::store::now(),
            remote: self.remote_status.clone(),
            upstream: needs
                .iter()
                .map(|need| UpstreamInfo {
                    step: need.clone(),
                    fingerprint: upstream.get(need).map(|f| f.chars().take(12).collect()),
                    unaccounted: self.unaccounted.contains(need),
                })
                .collect(),
            ..Default::default()
        }
    }

    fn file_report(&mut self, step: &str, report: CacheReport) {
        self.reports.insert(step.to_string(), report);
        self.fresh_report = Some(step.to_string());
    }

    /// The report that changed last, if it hasn't been taken yet.
    pub fn take_report(&mut self) -> Option<CacheReport> {
        let step = self.fresh_report.take()?;
        self.reports.get(&step).cloned()
    }

    /// Note what was (or wasn't) stored for a step that ran.
    fn stored(&mut self, step: &str, stored: StoredInfo) {
        if let Some(report) = self.reports.get_mut(step) {
            report.stored = Some(stored);
            self.fresh_report = Some(step.to_string());
        }
    }

    /// Add a reused entry's original build time to the running total.
    fn record_saved(&mut self, key: &str) {
        if let Ok(Some(entry)) = self.store.get(key) {
            self.stats.saved_ms += entry.duration_ms;
        }
    }

    fn context(&self) -> crate::cache::cli::WorkspaceContext<'_> {
        crate::cache::cli::WorkspaceContext {
            workspace: self.workspace.as_ref(),
            root: self.root.clone(),
            config: &self.config,
        }
    }
}

/// What to do about a step the cache isn't looking at.
/// Run disk-bound work — hashing, walking, resolving a Cargo closure — without
/// holding up the runtime it is called from.
///
/// Deciding about a step on a big workspace takes seconds, and done inline it
/// blocks its worker thread: the progress sent just before it (the step
/// showing as processing) sits queued on that thread until it is over, and so
/// does everything else waiting there. On a multi-threaded runtime the work
/// is moved off it; anywhere else (tests, a single-threaded runtime) it runs
/// where it is.
fn blocking<T>(work: impl FnOnce() -> T) -> T {
    use tokio::runtime::{Handle, RuntimeFlavor};
    match Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(work)
        }
        _ => work(),
    }
}

fn uncached_hints(config: &CacheConfig) -> Vec<String> {
    let mut hints = Vec::new();
    if !config.is_on() {
        hints.push(
            "Caching is off for this step. Set `cache.enabled: true` with the `inputs` it \
             reads (`ciabatta cache init` proposes them) to let it be reused."
                .to_string(),
        );
    } else if config.inputs.is_empty() {
        hints.push(
            "Caching is on but no `cache.inputs` are declared, so there is nothing to key \
             on. List the files this step reads."
                .to_string(),
        );
    }
    if !config.accounts_for_its_outputs() {
        hints.push(
            "It also declares no `cache.outputs`, so every step that needs it has to rebuild \
             after it runs. If it writes nothing a later step reads, set \
             `cache.no_outputs: true`."
                .to_string(),
        );
    }
    hints
}

/// What to change so a step that rebuilt can be reused next time.
///
/// Built from the same facts the inspector shows, so each line points at
/// something on screen rather than at a guess.
fn rebuild_hints(
    reason: &Reason,
    config: &CacheConfig,
    diff: Option<&crate::cache::diff::Diff>,
    has_previous: bool,
    blocked_by: &[String],
    remote: Option<&RemoteStatus>,
) -> Vec<String> {
    let mut hints = Vec::new();
    match reason {
        Reason::NeverBuilt if has_previous => hints.push(
            "Its inputs, variables and upstream steps match the previous build, so what \
             changed is something else in the key: its command, the enabled \
             CIABATTA_FEAT_* features, or the ciabatta version that computed it."
                .to_string(),
        ),
        Reason::NeverBuilt => hints.push(
            "This is the first build of this step with these inputs — the next run with \
             nothing changed should reuse it."
                .to_string(),
        ),
        Reason::NoOutputs => hints.push(
            "Declare `cache.outputs` for the files it writes so they can be stored and \
             restored. If it writes nothing a later step reads (a test, a lint), set \
             `cache.no_outputs: true` instead — it is then skipped when its inputs are \
             unchanged, and stops forcing the steps after it to rebuild."
                .to_string(),
        ),
        // Said below, from `blocked_by`, whatever the reason turned out to be.
        Reason::UpstreamReran { .. } => {}
        Reason::OutputsMissing { .. } => hints.push(
            "The entry for these inputs exists but its stored files are gone — usually \
             retention evicted them. It will be stored again after this run."
                .to_string(),
        ),
        Reason::OutputsModified { modified } => hints.push(format!(
            "Something changed {} after it was built. If another step writes there too, \
             two steps share an output and keep invalidating each other.",
            listed(&modified.iter().map(String::as_str).collect::<Vec<_>>())
        )),
        Reason::Forced => {
            hints.push("The run was started with --force, which ignores the cache.".to_string())
        }
        Reason::InputsChanged { .. } | Reason::EnvChanged { .. } => {}
    }

    // An upstream that ran without accounting for its outputs holds this step
    // back whether or not its key also moved — and when it did, the upstream is
    // usually why — so it is named regardless of the reason.
    for upstream in blocked_by {
        hints.push(format!(
            "{upstream} ran without declaring `cache.outputs`, so nothing can tell whether it \
             changed what this step reads, and this step has to rebuild after it every time. \
             Give {upstream} `cache.outputs`, or `cache.no_outputs: true` if it writes nothing \
             this step consumes."
        ));
    }

    if let Some(diff) = diff {
        // An input that is also one of this step's outputs changes every time
        // the step runs, so the step can never hit.
        let own_outputs: Vec<&str> = diff
            .files
            .iter()
            .map(|f| f.path.as_str())
            .filter(|path| {
                config
                    .outputs
                    .iter()
                    .any(|pattern| glob_covers(pattern, path))
            })
            .collect();
        if !own_outputs.is_empty() {
            hints.push(format!(
                "{} {} both an input and an output of this step, so every build changes its \
                 own key. Add {} to `cache.exclude`.",
                listed(&own_outputs),
                if own_outputs.len() == 1 { "is" } else { "are" },
                if own_outputs.len() == 1 { "it" } else { "them" },
            ));
        }
        // A blocked upstream's fingerprint moves for the reason given above;
        // calling it unreproducible as well would send somebody the wrong way.
        for upstream in diff
            .upstream
            .iter()
            .filter(|u| !blocked_by.contains(&u.step))
        {
            hints.push(format!(
                "{} produced different outputs than when this step was last built. If {} \
                 didn't change either, its build isn't reproducible — a timestamp or build \
                 id written into its outputs changes this step's key on every run.",
                upstream.step, upstream.step
            ));
        }
        for variable in &diff.env {
            hints.push(format!(
                "The declared variable {} changed since the last build.",
                variable.name
            ));
        }
    }

    if let Some(remote) = remote
        && !remote.connected
    {
        hints.push(format!(
            "The remote cache at {} wasn't reachable, so only the local cache was asked{}.",
            remote.url,
            remote
                .error
                .as_deref()
                .map(|e| format!(" ({e})"))
                .unwrap_or_default()
        ));
    }
    hints
}

/// Whether an output pattern covers `path` — a glob match, or a directory
/// pattern the path sits under.
fn glob_covers(pattern: &str, path: &str) -> bool {
    if glob::Pattern::new(&crate::cache::normalize_glob(pattern)).is_ok_and(|p| p.matches(path)) {
        return true;
    }
    let dir = pattern
        .trim_end_matches("/**/*")
        .trim_end_matches("/**")
        .trim_end_matches('/');
    !dir.is_empty() && !dir.contains('*') && path.starts_with(&format!("{dir}/"))
}

/// Paths named in a hint: the first five, then how many more. A hint is read
/// as a sentence, and the inspector's file tree has the full list.
fn listed(paths: &[&str]) -> String {
    const SHOWN: usize = 5;
    match paths.len() {
        0..=SHOWN => paths.join(", "),
        n => format!("{} and {} more", paths[..SHOWN].join(", "), n - SHOWN),
    }
}

/// Write the server-assigned project id back into the workspace config.
///
/// It's committed alongside the config on purpose: it's what makes every
/// checkout and every CI runner resolve to the same project rather than each
/// registering a new one under the same name.
pub fn record_project_id(root: &Path, id: &str) -> Result<()> {
    let path = crate::config::config_path(root)
        .ok_or_else(|| anyhow::anyhow!("no ciabatta config in {}", root.display()))?;
    let existing = std::fs::read_to_string(&path)?;

    // Spliced under the `cache.remote` mapping the user already wrote, so
    // their comments and layout survive — and scoped to that mapping, so a
    // registry's `url:` elsewhere in the file can't be mistaken for it.
    let rendered =
        crate::format::insert_nested(&existing, "cache", "remote", &format!("project: {id}"))?;
    // Only write it back if the result still loads.
    let parsed: CiabattaConfig =
        crate::format::from_str(&rendered, crate::format::Format::of_path(&path))?;
    anyhow::ensure!(
        parsed
            .cache
            .and_then(|c| c.remote)
            .and_then(|r| r.project)
            .as_deref()
            == Some(id),
        "the project id didn't survive being written into {}",
        path.display()
    );

    std::fs::write(&path, rendered)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ciab_cached_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cached_step(name: &str, needs: &[&str], outputs: &str) -> RunStep {
        RunStep {
            name: name.to_string(),
            run: Some(format!("make {name}")),
            needs: needs.iter().map(|n| n.to_string()).collect(),
            cache: Some(CacheConfig {
                enabled: Some(true),
                inputs: vec!["src/**/*".into()],
                outputs: vec![format!("{outputs}/**/*")],
                exclude: vec!["gen".into(), "out".into()],
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// Run `steps` through one session the way the engine does: decide, and
    /// for anything that runs, "build" it and store the result.
    async fn one_run(root: &Path, steps: &[RunStep]) -> Vec<String> {
        let mut session = Session::open(root, &CiabattaConfig::default()).unwrap();
        let env = HashMap::new();
        let mut outcomes = Vec::new();
        for step in steps {
            let action = session.before(step, &env).await.unwrap();
            let report = session.take_report().unwrap();
            outcomes.push(format!("{}:{}", step.name, report.outcome));
            if let Action::Run { token, .. } = action {
                if let Some(pattern) = step.cache.as_ref().unwrap().outputs.first() {
                    let dir = root.join(pattern.trim_end_matches("/**/*"));
                    std::fs::create_dir_all(&dir).unwrap();
                    std::fs::write(dir.join("built"), format!("{} output", step.name)).unwrap();
                }
                session.after(step, token, 5).await;
            }
        }
        outcomes
    }

    /// A variable a step declares by value keys it on that value. The engine
    /// layers a step's `env:` on only when the command runs, so the session
    /// has to apply it itself — it used to key on the name with an empty value,
    /// and changing `MODE: release` to `MODE: debug` was a cache hit.
    #[tokio::test]
    async fn a_value_in_the_steps_env_table_keys_it() {
        let root = scratch("stepenvvalue");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "fn lib() {}").unwrap();
        let key_for = |mode: &str| {
            let mut step = cached_step("build", &[], "out");
            step.env.insert("MODE".into(), mode.into());
            step
        };

        let mut session = Session::open(&root, &CiabattaConfig::default()).unwrap();
        session
            .before(&key_for("release"), &HashMap::new())
            .await
            .unwrap();
        let release = session.take_report().unwrap();
        session
            .before(&key_for("debug"), &HashMap::new())
            .await
            .unwrap();
        let debug = session.take_report().unwrap();

        assert_eq!(release.env, vec!["MODE".to_string()]);
        assert_ne!(release.key, debug.key);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The run view's file list is there from the moment the step is decided,
    /// with every input hashed, before the step has stored anything.
    #[tokio::test]
    async fn deciding_a_step_records_what_it_was_keyed_on() {
        let root = scratch("inspection");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "fn lib() {}").unwrap();
        let step = cached_step("build", &[], "out");

        let mut session = Session::open(&root, &CiabattaConfig::default()).unwrap();
        session.before(&step, &HashMap::new()).await.unwrap();
        let key = session.take_report().unwrap().key.unwrap();

        let store = Store::for_project(&root).unwrap();
        assert!(store.get(&key).unwrap().is_none(), "nothing stored yet");
        let inspection = store.inspection(&key).expect("an inspection record");
        assert_eq!(inspection.target, "build");
        assert_eq!(inspection.inputs.len(), 1);
        assert_eq!(inspection.inputs[0].path, "src/lib.rs");
        assert_eq!(inspection.inputs[0].sha256.len(), 64);
        assert_eq!(inspection.output_patterns, vec!["out/**/*".to_string()]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A reused step hands its dependents the fingerprint of what it *built*,
    /// not of whatever happens to be lying under its output globs now.
    ///
    /// It used to re-hash the globs, so one stray file next to a reused step's
    /// outputs changed its fingerprint, which changed every dependent's key:
    /// the upstream was reused and everything behind it rebuilt — while
    /// `dry-run`, which fingerprints from the entry, promised a hit.
    #[tokio::test]
    async fn a_reused_upstream_does_not_stop_its_dependents_being_reused() {
        let root = scratch("reusedupstream");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "fn lib() {}").unwrap();
        let steps = [
            cached_step("generate", &[], "gen"),
            cached_step("build", &["generate"], "out"),
        ];

        assert_eq!(
            one_run(&root, &steps).await,
            ["generate:rebuild", "build:rebuild"]
        );

        // Something else drops a file under `generate`'s output directory.
        std::fs::write(root.join("gen/stray"), "not generate's").unwrap();

        assert_eq!(
            one_run(&root, &steps).await,
            ["generate:fresh", "build:fresh"],
            "a reused upstream must not change the keys of the steps behind it"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// When a step is blocked by an upstream that can't account for itself,
    /// the report says which one, and what to change.
    #[tokio::test]
    async fn the_report_names_the_upstream_that_blocked_a_step() {
        let root = scratch("blockedreport");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "fn lib() {}").unwrap();
        let mut lint = cached_step("lint", &[], "unused");
        lint.cache.as_mut().unwrap().outputs.clear();
        let build = cached_step("build", &["lint"], "out");

        one_run(&root, &[lint.clone(), build.clone()]).await;

        let mut session = Session::open(&root, &CiabattaConfig::default()).unwrap();
        let env = HashMap::new();
        session.before(&lint, &env).await.unwrap();
        session.before(&build, &env).await.unwrap();
        let report = session.take_report().unwrap();
        assert_eq!(report.outcome, "rebuild");
        assert_eq!(report.blocked_by, ["lint"]);
        assert!(
            report.hints.iter().any(|h| h.contains("no_outputs: true")),
            "{:?}",
            report.hints
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// A step whose outputs sit inside its inputs: its report names them and
    /// leads its hints with what to change, and it is reused on the next run
    /// rather than invalidated by what it just wrote.
    #[tokio::test]
    async fn the_report_names_outputs_inside_the_inputs_and_the_step_still_hits() {
        let root = scratch("outputsininputs");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "fn lib() {}").unwrap();
        let mut build = cached_step("build", &[], "src/gen");
        build.cache.as_mut().unwrap().exclude.clear();

        assert_eq!(
            one_run(&root, std::slice::from_ref(&build)).await,
            ["build:rebuild"]
        );
        assert!(
            root.join("src/gen").exists(),
            "the run should have written into src/gen"
        );

        let mut session = Session::open(&root, &CiabattaConfig::default()).unwrap();
        session.before(&build, &HashMap::new()).await.unwrap();
        let report = session.take_report().unwrap();
        assert_eq!(report.outcome, "fresh", "{report:?}");
        assert!(!report.outputs_in_inputs.is_empty());
        assert!(
            report
                .outputs_in_inputs
                .iter()
                .all(|p| p.starts_with("src/gen/")),
            "{:?}",
            report.outputs_in_inputs
        );
        assert!(report.hints[0].contains("match both"), "{:?}", report.hints);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_project_id_is_written_back_without_disturbing_the_config() {
        let root = scratch("projectid");
        std::fs::create_dir_all(root.join(".ciabatta")).unwrap();
        std::fs::write(
            root.join(".ciabatta/ciabatta.yaml"),
            "# my comment\nworkspace:\n  name: api\n\ncache:\n  enabled: true\n  \
             inputs: [\"src/**/*\"]\n  remote:\n    url: http://cache:8380\n",
        )
        .unwrap();

        record_project_id(&root, "7f3a-1234").unwrap();

        let rendered = std::fs::read_to_string(root.join(".ciabatta/ciabatta.yaml")).unwrap();
        assert!(rendered.contains("# my comment"), "comments must survive");

        let config: CiabattaConfig =
            crate::format::load(&root.join(".ciabatta/ciabatta.yaml")).unwrap();
        let remote = config.cache.unwrap().remote.unwrap();
        assert_eq!(remote.url, "http://cache:8380");
        assert_eq!(remote.project.as_deref(), Some("7f3a-1234"));
        assert_eq!(config.workspace.unwrap().name.as_deref(), Some("api"));

        let _ = std::fs::remove_dir_all(&root);
    }

    /// Re-registering against a server that hands back a different id has to
    /// overwrite the committed one.
    ///
    /// It used to append a second `project:`, so the document no longer parsed
    /// (`duplicate field`), the write was abandoned, and the id could never be
    /// updated — every run registered a brand-new project and the remote cache
    /// never hit.
    #[test]
    fn an_existing_project_id_is_replaced_rather_than_duplicated() {
        let root = scratch("projectidagain");
        std::fs::create_dir_all(root.join(".ciabatta")).unwrap();
        let path = root.join(".ciabatta/ciabatta.yaml");
        std::fs::write(
            &path,
            "workspace:\n  name: api\n\ncache:\n  enabled: true\n  remote:\n    \
             project: old-id\n    url: http://cache:8380\n    # `project` is filled in \
             by the server.\n",
        )
        .unwrap();

        record_project_id(&root, "new-id").unwrap();

        let rendered = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            rendered.matches("project:").count(),
            1,
            "one project id, not two: {rendered}"
        );
        assert!(
            rendered.contains("# `project` is filled in"),
            "comments survive"
        );

        let config: CiabattaConfig = crate::format::load(&path).unwrap();
        let remote = config.cache.unwrap().remote.unwrap();
        assert_eq!(remote.project.as_deref(), Some("new-id"));
        assert_eq!(remote.url, "http://cache:8380");

        // And doing it twice is stable rather than accumulating keys.
        record_project_id(&root, "third-id").unwrap();
        let again = std::fs::read_to_string(&path).unwrap();
        assert_eq!(again.matches("project:").count(), 1);
        let config: CiabattaConfig = crate::format::load(&path).unwrap();
        assert_eq!(
            config.cache.unwrap().remote.unwrap().project.as_deref(),
            Some("third-id")
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_config_with_no_remote_is_reported_rather_than_mangled() {
        let root = scratch("noremote");
        std::fs::create_dir_all(root.join(".ciabatta")).unwrap();
        let path = root.join(".ciabatta/ciabatta.yaml");
        std::fs::write(&path, "workspace:\n  name: api\n").unwrap();

        assert!(record_project_id(&root, "abc").is_err());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "workspace:\n  name: api\n",
            "a failure must leave the config exactly as it was"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stats_summarize_only_when_there_is_something_to_say() {
        assert!(Stats::default().summary().is_none());

        let stats = Stats {
            fresh: 2,
            restored: 1,
            rebuilt: 3,
            uncached: 0,
            saved_ms: 90_000,
        };
        assert_eq!(stats.reused(), 3);
        assert_eq!(
            stats.summary().unwrap(),
            "cache: 3 reused, 3 built — about 1m 30s not spent"
        );

        // No measured saving → no claim about one.
        let stats = Stats {
            rebuilt: 1,
            ..Default::default()
        };
        assert_eq!(stats.summary().unwrap(), "cache: 0 reused, 1 built");
    }

    fn write(dir: &Path, rel: &str, body: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    fn step(name: &str, needs: &[&str], cache: CacheConfig) -> RunStep {
        RunStep {
            name: name.to_string(),
            run: Some(format!("make {name}")),
            needs: needs.iter().map(|s| s.to_string()).collect(),
            cache: Some(cache),
            ..Default::default()
        }
    }

    /// Settings a step can be reused on, and the same settings with the one
    /// thing missing that makes a rerun accountable.
    fn configs() -> (CacheConfig, CacheConfig) {
        let cached = CacheConfig {
            enabled: Some(true),
            inputs: vec!["src/**/*".into()],
            outputs: vec!["dist/**/*".into()],
            exclude: vec!["dist".into()],
            ..Default::default()
        };
        let no_outputs = CacheConfig {
            outputs: Vec::new(),
            ..cached.clone()
        };
        (cached, no_outputs)
    }

    /// Run every step through the session, as the engine does: ask, then store
    /// what a step that ran produced.
    async fn run_all(session: &mut Session, steps: &[RunStep]) -> Vec<Option<String>> {
        let env = HashMap::new();
        let mut notes = Vec::new();
        for step in steps {
            match session.before(step, &env).await.unwrap() {
                Action::Run { note, token } => {
                    session.after(step, token, 5).await;
                    notes.push(note.or(Some(String::new())));
                }
                Action::Skip { .. } => notes.push(None),
            }
        }
        notes
    }

    /// The runner has to withdraw reuse for the same reason `dry-run` predicts
    /// it will: an upstream that reran and can't say what it produced.
    #[tokio::test]
    async fn a_step_behind_an_unaccountable_rerun_is_not_reused() {
        let root = scratch("rerun");
        write(&root, "src/a.rs", "fn a() {}");
        write(&root, "dist/out", "built");
        let (cached, no_outputs) = configs();
        let steps = vec![
            step("generate", &[], no_outputs),
            step("build", &["generate"], cached),
        ];

        // First run: nothing is cached, so both run and `build` is stored.
        let mut session = Session::open(&root, &CiabattaConfig::default()).unwrap();
        assert_eq!(
            run_all(&mut session, &steps)
                .await
                .iter()
                .filter(|n| n.is_some())
                .count(),
            2,
            "nothing is built yet, so nothing can be skipped"
        );

        // Second run, with not one file touched. `build`'s key is unchanged —
        // but `generate` ran again and nothing recorded what it did.
        let mut session = Session::open(&root, &CiabattaConfig::default()).unwrap();
        let notes = run_all(&mut session, &steps).await;
        let build = notes[1]
            .as_ref()
            .expect("build must not be reused behind an upstream that reran");
        assert!(
            build.contains("generate") && build.contains("cache.outputs"),
            "the reason must name the step and what it's missing: {build}"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// `--force` reruns what the cache would have skipped, and stores what it
    /// produces, so the ordinary run after it reuses everything again.
    #[tokio::test]
    async fn a_forced_run_reruns_everything_and_still_stores_it() {
        let root = scratch("forced");
        write(&root, "src/a.rs", "fn a() {}");
        write(&root, "gen/stub.rs", "// generated");
        write(&root, "dist/out", "built");
        let (cached, _) = configs();
        let generates = CacheConfig {
            outputs: vec!["gen/**/*".into()],
            exclude: vec!["dist".into(), "gen".into()],
            ..cached.clone()
        };
        let steps = vec![
            step("generate", &[], generates),
            step("build", &["generate"], cached),
        ];

        let mut session = Session::open(&root, &CiabattaConfig::default()).unwrap();
        run_all(&mut session, &steps).await;

        let mut session = Session::open(&root, &CiabattaConfig::default()).unwrap();
        session.force();
        let notes = run_all(&mut session, &steps).await;
        assert!(
            notes.iter().all(|n| n.is_some()),
            "a forced run must run every step on a warm cache: {notes:?}"
        );
        assert_eq!(session.stats.rebuilt, 2);

        let mut session = Session::open(&root, &CiabattaConfig::default()).unwrap();
        let notes = run_all(&mut session, &steps).await;
        assert!(
            notes.iter().all(|n| n.is_none()),
            "what the forced run produced must be reusable: {notes:?}"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// The other half of the same rule: an upstream that *can* prove its
    /// outputs didn't move must not cost its dependents a rerun.
    #[tokio::test]
    async fn a_step_behind_an_accountable_upstream_is_still_reused() {
        let root = scratch("accountable");
        write(&root, "src/a.rs", "fn a() {}");
        write(&root, "gen/stub.rs", "// generated");
        write(&root, "dist/out", "built");
        let (cached, _) = configs();
        let generates = CacheConfig {
            outputs: vec!["gen/**/*".into()],
            exclude: vec!["dist".into(), "gen".into()],
            ..cached.clone()
        };
        let steps = vec![
            step("generate", &[], generates),
            step("build", &["generate"], cached),
        ];

        let mut session = Session::open(&root, &CiabattaConfig::default()).unwrap();
        run_all(&mut session, &steps).await;

        let mut session = Session::open(&root, &CiabattaConfig::default()).unwrap();
        let notes = run_all(&mut session, &steps).await;
        assert!(
            notes.iter().all(|n| n.is_none()),
            "an unchanged graph must reuse everything: {notes:?}"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// Decisions share what they learned about the tree, but only until a step
    /// ends: the next one has to see what it wrote.
    #[tokio::test]
    async fn a_step_that_ends_is_seen_by_the_next_decision() {
        let root = scratch("shared_until_a_step_ends");
        write(&root, "src/a.rs", "fn a() {}");
        write(&root, "dist/out", "built");
        let (cached, _) = configs();
        let build = step("build", &[], cached);
        let codegen = step("codegen", &[], CacheConfig::default());
        let env = HashMap::new();
        let mut session = Session::open(&root, &CiabattaConfig::default()).unwrap();
        run_all(&mut session, std::slice::from_ref(&build)).await;
        assert!(matches!(
            session.before(&build, &env).await.unwrap(),
            Action::Skip { .. }
        ));

        let Action::Run { token, .. } = session.before(&codegen, &env).await.unwrap() else {
            panic!("a step that isn't cached runs");
        };
        write(&root, "src/a.rs", "fn a() { generated() }");
        session.after(&codegen, token, 5).await;
        assert!(
            matches!(
                session.before(&build, &env).await.unwrap(),
                Action::Run { .. }
            ),
            "what codegen wrote has to rebuild it"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A step that will run is keyed on the files as they are when it starts,
    /// not as an earlier decision read them: its result is stored under that
    /// key, and handed to everyone who has those files.
    #[tokio::test]
    async fn a_step_about_to_run_is_keyed_on_the_files_as_they_are() {
        let root = scratch("shared_rebuild");
        write(&root, "src/a.rs", "fn a() {}");
        write(&root, "dist/out", "built");
        let (cached, _) = configs();
        let build = step("build", &[], cached.clone());
        let env = HashMap::new();
        let mut session = Session::open(&root, &CiabattaConfig::default()).unwrap();
        run_all(&mut session, std::slice::from_ref(&build)).await;
        assert!(matches!(
            session.before(&build, &env).await.unwrap(),
            Action::Skip { .. }
        ));

        // Somebody saves a file while the run is deciding.
        write(&root, "src/a.rs", "fn a() { edited() }");
        let other = step("other", &[], cached);
        let Action::Run { token, .. } = session.before(&other, &env).await.unwrap() else {
            panic!("it has never been built");
        };
        assert_eq!(
            token.inputs[0].sha256,
            crate::cache::hash_file(&root.join("src/a.rs")).unwrap()
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A step that failed left the tree in a state nothing recorded, so what
    /// runs on past it — by recovery, or because the failure was tolerated —
    /// can't be served from the cache either.
    #[tokio::test]
    async fn nothing_downstream_of_a_failed_step_is_reused() {
        let root = scratch("failed");
        write(&root, "src/a.rs", "fn a() {}");
        write(&root, "gen/stub.rs", "// generated");
        write(&root, "dist/out", "built");
        let (cached, _) = configs();
        let generates = CacheConfig {
            outputs: vec!["gen/**/*".into()],
            exclude: vec!["dist".into(), "gen".into()],
            ..cached.clone()
        };
        let steps = vec![
            step("generate", &[], generates),
            step("build", &["generate"], cached),
        ];

        let mut session = Session::open(&root, &CiabattaConfig::default()).unwrap();
        run_all(&mut session, &steps).await;

        // This time `generate` fails — the engine says so — and the run carries
        // on to `build`, whose key hasn't moved.
        let mut session = Session::open(&root, &CiabattaConfig::default()).unwrap();
        session.mark_unaccounted("generate");
        match session.before(&steps[1], &HashMap::new()).await.unwrap() {
            Action::Run { .. } => {}
            Action::Skip { note } => {
                panic!("build was reused behind a failed upstream: {note}")
            }
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_session_opens_even_where_there_is_nothing_cached_yet() {
        let root = scratch("open");
        let session = Session::open(&root, &CiabattaConfig::default());
        assert!(session.is_some(), "an empty project still gets a session");
        let _ = std::fs::remove_dir_all(&root);
    }
}

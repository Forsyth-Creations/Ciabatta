//! Watch routes: run a command, stream its output, search it, bookmark it.
//!
//! This is where daemon ownership matters most. The old `ciabatta watch` held
//! the child process in the CLI process itself, so closing the terminal — or
//! Ctrl-C — killed the thing you were watching. Here the daemon spawns and owns
//! it, the CLI is just the first subscriber, and a session outlives the command
//! that started it.
//!
//! New output reaches the browser over SSE. The old page polled `/state.json`
//! on a timer; now [`crate::watch::WatchState`] notifies subscribers directly,
//! so an idle session costs nothing and a busy one has no added latency.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::{Path, Query, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::stream::Stream;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::daemon::app::AppState;
use crate::daemon::watch_store::{self, StoredSession, WatchStore};
use crate::watch::{Stream as LineStream, WatchState};

use super::{RouteError, RouteResult};

/// How many lines a snapshot returns by default.
const DEFAULT_LIMIT: usize = 2_000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/watch/sessions", get(list).post(create))
        .route("/api/watch/sessions/{id}", get(detail).delete(close))
        .route("/api/watch/triage", get(triage))
        .route("/api/watch/sessions/{id}/stream", get(stream))
        .route("/api/watch/sessions/{id}/stop", post(stop))
        .route("/api/watch/sessions/{id}/search", get(search))
        .route("/api/watch/sessions/{id}/export", get(export))
        .route("/api/watch/sessions/{id}/bookmarks", post(add_bookmark))
        .route(
            "/api/watch/sessions/{id}/bookmarks/delete",
            post(remove_bookmark),
        )
        .route("/api/watch/sessions/{id}/tags", post(set_tags))
        .route("/api/watch/tags", get(all_tags))
        .route("/api/watch/sessions/{id}/triggers", post(add_trigger))
        .route(
            "/api/watch/sessions/{id}/triggers/delete",
            post(remove_trigger),
        )
}

// ─── Sessions ───────────────────────────────────────────────────────────────

/// One watched command.
pub struct Session {
    pub id: u64,
    pub project: String,
    pub command: String,
    /// What this session is, when the command line doesn't say it — the node id
    /// the caller gave it.
    pub label: Option<String>,
    pub created_at: String,
    /// The line cap the session was started with, kept so a restored session
    /// keeps the same one.
    pub max_lines: usize,
    /// Labels someone put on the session to find it again. Persisted.
    pub tags: Mutex<Vec<String>>,
    pub state: Arc<WatchState>,
    /// How much of the session is already on disk.
    journal: Mutex<Journal>,
}

/// What has been written to the session's files so far.
#[derive(Default)]
struct Journal {
    /// The newest line already in the log file.
    flushed_seq: u64,
    /// How many lines the log file holds, to know when to compact it.
    lines_in_file: usize,
    /// The metadata last written, so an unchanged session isn't rewritten
    /// every tick.
    last_meta: Option<String>,
}

impl Session {
    fn summary(&self) -> Value {
        json!({
            "id": self.id,
            "project": self.project,
            "command": self.command,
            "label": self.label,
            "created_at": self.created_at,
            "running": self.state.is_running(),
            "lines": self.state.seq().saturating_sub(1),
            "tags": *self.tags.lock().unwrap(),
        })
    }

    fn stored(&self) -> StoredSession {
        let (status, started_at, next_seq) = self.state.journal_info();
        StoredSession {
            version: watch_store::version(),
            id: self.id,
            project: self.project.clone(),
            command: self.command.clone(),
            label: self.label.clone(),
            created_at: self.created_at.clone(),
            started_at,
            max_lines: self.max_lines,
            tags: self.tags.lock().unwrap().clone(),
            status,
            next_seq,
        }
    }
}

/// Every watch session the daemon owns, across all projects.
#[derive(Default)]
pub struct Sessions {
    inner: Mutex<HashMap<u64, Arc<Session>>>,
    next_id: AtomicU64,
    /// The sessions on disk. `None` in tests, or if the state directory
    /// couldn't be opened — sessions then live in memory only, as they did
    /// before 0.12.1.
    store: Option<WatchStore>,
}

/// How often a running session's new output is written to disk.
const FLUSH_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

impl Sessions {
    /// Sessions in memory only.
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            store: None,
        }
    }

    /// Open the session store and restore whatever the last daemon left,
    /// expiring finished sessions older than `ttl_hours` (zero keeps them).
    pub fn open(ttl_hours: u64) -> Self {
        let store = match WatchStore::open() {
            Ok(store) => store,
            Err(err) => {
                tracing::warn!("watch history is disabled: {err:#}");
                return Self::new();
            }
        };
        Self::restore(store, ttl_hours)
    }

    fn restore(store: WatchStore, ttl_hours: u64) -> Self {
        let mut inner = HashMap::new();
        let mut highest = 0;
        for (meta, lines) in store.load_all(ttl_hours) {
            highest = highest.max(meta.id);
            let lines_in_file = lines.len();
            let state = match WatchState::restore(
                &meta.command,
                meta.max_lines,
                meta.started_at.clone(),
                lines,
                meta.next_seq,
                meta.status.clone(),
            ) {
                Ok(state) => Arc::new(state),
                Err(err) => {
                    tracing::warn!(
                        session = meta.id,
                        "couldn't restore a watch session: {err:#}"
                    );
                    continue;
                }
            };
            let session = Arc::new(Session {
                id: meta.id,
                project: meta.project,
                command: meta.command,
                label: meta.label,
                created_at: meta.created_at,
                max_lines: meta.max_lines,
                tags: Mutex::new(meta.tags),
                journal: Mutex::new(Journal {
                    flushed_seq: state.seq().saturating_sub(1),
                    lines_in_file,
                    last_meta: None,
                }),
                state,
            });
            inner.insert(session.id, session);
        }
        if !inner.is_empty() {
            tracing::info!(sessions = inner.len(), "restored watch sessions");
        }
        let sessions = Self {
            inner: Mutex::new(inner),
            next_id: AtomicU64::new(highest + 1),
            store: Some(store),
        };
        // Write the restored status back, so a session interrupted by the
        // restart reads as interrupted on disk too, not as still running.
        for session in sessions.list() {
            sessions.flush(&session);
        }
        sessions
    }

    fn insert(&self, session: Session) -> Arc<Session> {
        let session = Arc::new(session);
        self.inner
            .lock()
            .unwrap()
            .insert(session.id, session.clone());
        self.flush(&session);
        session
    }

    fn get(&self, id: u64) -> Option<Arc<Session>> {
        self.inner.lock().unwrap().get(&id).cloned()
    }

    fn remove(&self, id: u64) -> Option<Arc<Session>> {
        let session = self.inner.lock().unwrap().remove(&id);
        if session.is_some()
            && let Some(store) = &self.store
        {
            store.delete(id);
        }
        session
    }

    fn list(&self) -> Vec<Arc<Session>> {
        let mut all: Vec<Arc<Session>> = self.inner.lock().unwrap().values().cloned().collect();
        all.sort_by_key(|s| std::cmp::Reverse(s.id));
        all
    }

    fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Write whatever the session has that the disk doesn't: new lines are
    /// appended, and the metadata is rewritten if it changed.
    ///
    /// Best effort, like the run history: a full disk is worth a warning in
    /// the daemon log, not a failure of the command being watched.
    fn flush(&self, session: &Session) {
        let Some(store) = &self.store else { return };
        // A session discarded while a flush was due must not be written back.
        if !self.inner.lock().unwrap().contains_key(&session.id) {
            return;
        }
        let mut journal = session.journal.lock().unwrap();

        let new = session.state.lines_after(journal.flushed_seq);
        let written = if journal.lines_in_file + new.len() > session.max_lines.saturating_mul(2) {
            // Compact: the file has grown to twice what the buffer keeps.
            let all = session.state.lines_after(0);
            store
                .rewrite_lines(session.id, &all)
                .map(|()| (all.len(), all.last().map(|l| l.seq)))
        } else {
            store
                .append_lines(session.id, &new)
                .map(|()| (journal.lines_in_file + new.len(), new.last().map(|l| l.seq)))
        };
        match written {
            Ok((count, last)) => {
                journal.lines_in_file = count;
                if let Some(seq) = last {
                    journal.flushed_seq = seq;
                }
            }
            Err(err) => {
                tracing::warn!(session = session.id, "couldn't save watch output: {err:#}")
            }
        }

        let meta = session.stored();
        let text = serde_json::to_string(&meta).unwrap_or_default();
        if journal.last_meta.as_deref() != Some(text.as_str()) {
            match store.save_meta(&meta) {
                Ok(()) => journal.last_meta = Some(text),
                Err(err) => {
                    tracing::warn!(session = session.id, "couldn't save watch session: {err:#}")
                }
            }
        }
    }

    /// Keep a running session's journal current until its command exits.
    fn journal(self: &Arc<Self>, id: u64) {
        if self.store.is_none() {
            return;
        }
        let sessions = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(FLUSH_EVERY).await;
                let Some(session) = sessions.get(id) else {
                    break;
                };
                let running = session.state.is_running();
                sessions.flush(&session);
                if !running {
                    // The pipes can still be draining after the exit is
                    // recorded; one more pass picks up the last lines.
                    tokio::time::sleep(FLUSH_EVERY).await;
                    sessions.flush(&session);
                    break;
                }
            }
        });
    }

    /// Stop every running session and write everything down. Called on daemon
    /// shutdown so watched commands don't outlive the daemon that owns them,
    /// and their output survives it.
    pub fn stop_all(&self) {
        for session in self.list() {
            let _ = session.state.stop();
            self.flush(&session);
        }
    }
}

// ─── Payloads ───────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct CreatePayload {
    project: String,
    /// The shell command line. Runs through `sh -c` (or `cmd /C`), so pipes and
    /// `&&` work.
    command: String,
    #[serde(default)]
    triggers: Vec<String>,
    #[serde(default = "default_max_lines")]
    max_lines: usize,
    /// A human name for the session, when the command line alone doesn't say
    /// what it is. A caller that knows better than the command line sets it, so the
    /// session it leaves behind is identifiable as "that step from that run".
    #[serde(default)]
    label: Option<String>,
    /// Where to run, relative to the project root.
    #[serde(default)]
    cwd: Option<String>,
    /// Environment variables layered over the daemon's own.
    #[serde(default)]
    env: HashMap<String, String>,
    /// Tags to start the session with.
    #[serde(default)]
    tags: Vec<String>,
}

fn default_max_lines() -> usize {
    200_000
}

#[derive(Deserialize)]
pub struct AfterQuery {
    #[serde(default)]
    after: u64,
    #[serde(default = "default_limit")]
    limit: usize,
}

#[derive(Deserialize)]
pub struct ExportQuery {
    /// Prefix every line with when it arrived. Off by default: useful for a
    /// hang, noise in a stack trace.
    #[serde(default)]
    timestamps: bool,
}

fn default_limit() -> usize {
    DEFAULT_LIMIT
}

#[derive(Deserialize)]
pub struct SearchQuery {
    #[serde(default)]
    q: String,
    /// `any` (default) or `all`.
    #[serde(default)]
    mode: String,
    #[serde(default)]
    regex: bool,
    /// `stdout`, `stderr`, or absent for both.
    #[serde(default)]
    stream: Option<String>,
}

#[derive(Deserialize)]
pub struct TriageQuery {
    a: u64,
    b: u64,
    /// How similar two lines must be to pair as "similar", 0–1.
    #[serde(default)]
    threshold: Option<f64>,
    /// A regex cut out of every line before comparing, for a prefix the
    /// built-in timestamp and id masks don't recognise.
    #[serde(default)]
    ignore: Option<String>,
}

#[derive(Deserialize)]
pub struct AddBookmarkPayload {
    seq: u64,
    label: String,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Deserialize)]
pub struct AddTriggerPayload {
    pattern: String,
    #[serde(default)]
    is_regex: bool,
}

#[derive(Deserialize, Serialize)]
pub struct IdPayload {
    id: u64,
}

// ─── Handlers ───────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct ListQuery {
    /// Only sessions carrying this tag (ignoring case).
    #[serde(default)]
    tag: Option<String>,
}

async fn list(State(state): State<AppState>, Query(query): Query<ListQuery>) -> Json<Vec<Value>> {
    Json(
        state
            .watch
            .list()
            .iter()
            .filter(|s| {
                query
                    .tag
                    .as_deref()
                    .is_none_or(|tag| super::has_tag(&s.tags.lock().unwrap(), tag))
            })
            .map(|s| s.summary())
            .collect(),
    )
}

#[derive(Deserialize)]
pub struct TagsPayload {
    tags: Vec<String>,
}

/// Replace a session's tags. The list sent is the list kept — a set, not a
/// merge — so removing a tag is sending the list without it.
async fn set_tags(
    State(state): State<AppState>,
    Path(id): Path<u64>,
    Json(payload): Json<TagsPayload>,
) -> RouteResult<Json<Value>> {
    let session = session(&state, id)?;
    let tags = super::normalize_tags(payload.tags)?;
    *session.tags.lock().unwrap() = tags;
    state.watch.flush(&session);
    // Wake the session's stream so an open page shows the change.
    session.state.touch();
    Ok(Json(session.summary()))
}

/// Every tag in use on a watch session, for suggestions.
async fn all_tags(State(state): State<AppState>) -> Json<Vec<String>> {
    let mut tags: Vec<String> = Vec::new();
    for session in state.watch.list() {
        for tag in session.tags.lock().unwrap().iter() {
            if !super::has_tag(&tags, tag) {
                tags.push(tag.clone());
            }
        }
    }
    tags.sort_by_key(|t| t.to_lowercase());
    Json(tags)
}

/// Start a command and return the new session.
async fn create(
    State(state): State<AppState>,
    Json(payload): Json<CreatePayload>,
) -> RouteResult<Json<Value>> {
    let root = state.project_root(&payload.project)?;

    // A relative `cwd` is joined onto the project root, and must stay inside
    // it: a session is scoped to a project, and an escaping path would quietly
    // run somewhere the caller never named.
    let cwd = match payload.cwd.as_deref() {
        None => root.clone(),
        Some(rel) => {
            let joined = root.join(rel);
            let resolved = joined
                .canonicalize()
                .map_err(|_| RouteError::bad_request(format!("No such directory: {rel}")))?;
            let root_resolved = root.canonicalize().unwrap_or_else(|_| root.clone());
            if !resolved.starts_with(&root_resolved) {
                return Err(RouteError::bad_request(format!(
                    "cwd '{rel}' is outside the project"
                )));
            }
            resolved
        }
    };

    let tags = super::normalize_tags(payload.tags)?;
    let watch_state = Arc::new(
        WatchState::new(&payload.command, payload.max_lines).map_err(RouteError::bad_request)?,
    );

    // Seed any triggers supplied with the request (deduped against ones
    // persisted from a previous run of the same command).
    for pattern in &payload.triggers {
        watch_state
            .add_trigger(pattern, false)
            .map_err(RouteError::bad_request)?;
    }

    watch_state
        .spawn(&payload.command, &cwd, &payload.env)
        .map_err(RouteError::bad_request)?;

    let session = state.watch.insert(Session {
        id: state.watch.next_id(),
        project: payload.project,
        command: payload.command,
        label: payload.label,
        created_at: chrono::Local::now().to_rfc3339(),
        max_lines: payload.max_lines.max(1),
        tags: Mutex::new(tags),
        state: watch_state,
        journal: Mutex::default(),
    });
    state.watch.journal(session.id);

    Ok(Json(session.summary()))
}

/// A snapshot: session metadata plus lines after `after`.
async fn detail(
    State(state): State<AppState>,
    Path(id): Path<u64>,
    Query(query): Query<AfterQuery>,
) -> RouteResult<Json<Value>> {
    let session = session(&state, id)?;
    let mut value = session.state.state_json(query.after, query.limit);
    value["session"] = session.summary();
    Ok(Json(value))
}

/// The whole session as a plain-text transcript, ready to save or send on.
///
/// Served as a download rather than JSON the browser has to reassemble: the
/// point of the button is to end up with a file you can attach to a ticket, and
/// a 200,000-line log is not something to route through a JSON parser and a
/// string join in the page.
///
/// `?timestamps=true` prefixes each line with its arrival time.
async fn export(
    State(state): State<AppState>,
    Path(id): Path<u64>,
    Query(query): Query<ExportQuery>,
) -> RouteResult<axum::response::Response> {
    use axum::http::header;
    use axum::response::IntoResponse;

    let session = session(&state, id)?;
    let meta = crate::watch::TranscriptMeta {
        id: session.id,
        command: &session.command,
        label: session.label.as_deref(),
        created_at: &session.created_at,
    };
    let body = session.state.transcript(&meta, query.timestamps);

    Ok((
        [
            (
                header::CONTENT_TYPE,
                "text/plain; charset=utf-8".to_string(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{}\"", meta.filename()),
            ),
        ],
        body,
    )
        .into_response())
}

/// Live output as Server-Sent Events.
///
/// Each event carries the lines added since the client's last sequence number,
/// so a reconnecting client can resume with `?after=` and miss nothing that is
/// still in the ring buffer.
async fn stream(
    State(state): State<AppState>,
    Path(id): Path<u64>,
    Query(query): Query<AfterQuery>,
) -> RouteResult<Sse<impl Stream<Item = Result<Event, Infallible>>>> {
    let session = session(&state, id)?;
    let mut after = query.after;

    let events = async_stream::stream! {
        loop {
            // Capture "is it still running" *before* reading the lines, so a
            // process that exits between the two reads doesn't cause the final
            // lines to be dropped: worst case we send one extra empty frame.
            let running = session.state.is_running();
            let mut payload = session.state.state_json(after, DEFAULT_LIMIT);

            // Advance past the highest line actually sent — not `next_seq`,
            // which would skip everything beyond the batch limit when a burst
            // of output arrives at once.
            let sent = payload["lines"]
                .as_array()
                .and_then(|lines| lines.last())
                .and_then(|line| line["seq"].as_u64());
            let more_pending = match sent {
                Some(seq) => {
                    after = seq;
                    // A full batch means the buffer still holds more.
                    payload["lines"].as_array().is_some_and(|l| l.len() >= DEFAULT_LIMIT)
                }
                None => false,
            };

            payload["session"] = session.summary();
            if let Ok(event) = Event::default().json_data(&payload) {
                yield Ok(event);
            }

            // Loop straight back round while a burst is still draining, rather
            // than waiting for the next line to arrive.
            if more_pending {
                continue;
            }

            // The process is gone and the client has everything: close the
            // stream rather than leaving it open forever.
            if !running {
                break;
            }

            session.state.changed().await;
        }
    };

    // The keep-alive comment stops idle proxies (and some browsers) from
    // deciding a quiet session has died.
    Ok(Sse::new(events).keep_alive(KeepAlive::default()))
}

/// Stop the watched process, leaving the session and its buffer in place.
async fn stop(State(state): State<AppState>, Path(id): Path<u64>) -> RouteResult<Json<Value>> {
    let session = session(&state, id)?;
    session.state.stop().map_err(RouteError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

/// Stop the process (if running) and forget the session entirely.
async fn close(State(state): State<AppState>, Path(id): Path<u64>) -> RouteResult<Json<Value>> {
    let Some(session) = state.watch.remove(id) else {
        return Err(RouteError::not_found(format!("No watch session {id}")));
    };
    // Best effort: an already-exited process has no pid to signal.
    let _ = session.state.stop();
    Ok(Json(json!({ "ok": true })))
}

async fn search(
    State(state): State<AppState>,
    Path(id): Path<u64>,
    Query(query): Query<SearchQuery>,
) -> RouteResult<Json<Value>> {
    let session = session(&state, id)?;

    let terms: Vec<String> = query
        .q
        .split([',', ' '])
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect();

    if terms.is_empty() {
        return Ok(Json(json!({ "lines": [], "total": 0, "capped": false })));
    }

    let stream_filter = match query.stream.as_deref() {
        Some("stdout") => Some(LineStream::Stdout),
        Some("stderr") => Some(LineStream::Stderr),
        _ => None,
    };

    let (lines, total) = session.state.search_lines(
        &terms,
        query.mode == "all",
        query.regex,
        stream_filter,
        DEFAULT_LIMIT,
    );

    Ok(Json(json!({
        "lines": lines,
        "total": total,
        "capped": total > lines.len(),
    })))
}

/// Compare two sessions' logs: what they share, what's reworded, and what
/// only one of them printed. See [`crate::watch::triage`].
async fn triage(
    State(state): State<AppState>,
    Query(query): Query<TriageQuery>,
) -> RouteResult<Json<Value>> {
    use crate::watch::triage;

    let a = session(&state, query.a)?;
    let b = session(&state, query.b)?;

    let mut opts = triage::Options::default();
    if let Some(t) = query.threshold {
        if !(0.0..=1.0).contains(&t) {
            return Err(RouteError::bad_request("threshold must be between 0 and 1"));
        }
        opts.threshold = t;
    }
    if let Some(pattern) = query.ignore.as_deref().filter(|p| !p.trim().is_empty()) {
        opts.ignore = Some(regex::Regex::new(pattern).map_err(|e| {
            RouteError::bad_request(format!("The ignore pattern isn't a valid regex: {e}"))
        })?);
    }

    // Copy the lines out first so neither session's output is held up, then
    // compare off the async runtime: two full buffers take a moment.
    let (lines_a, lines_b) = (a.state.plain_lines(), b.state.plain_lines());
    let report = tokio::task::spawn_blocking(move || triage::compare(&lines_a, &lines_b, &opts))
        .await
        .map_err(|e| internal(format!("Triage failed: {e}")))?;

    let mut value =
        serde_json::to_value(report).map_err(|e| internal(format!("Triage failed: {e}")))?;
    value["session_a"] = a.summary();
    value["session_b"] = b.summary();
    Ok(Json(value))
}

async fn add_bookmark(
    State(state): State<AppState>,
    Path(id): Path<u64>,
    Json(payload): Json<AddBookmarkPayload>,
) -> RouteResult<Json<Value>> {
    let session = session(&state, id)?;
    let bookmark_id = session
        .state
        .add_bookmark(payload.seq, &payload.label, payload.note);
    Ok(Json(json!({ "id": bookmark_id })))
}

async fn remove_bookmark(
    State(state): State<AppState>,
    Path(id): Path<u64>,
    Json(payload): Json<IdPayload>,
) -> RouteResult<Json<Value>> {
    session(&state, id)?.state.remove_bookmark(payload.id);
    Ok(Json(json!({ "ok": true })))
}

async fn add_trigger(
    State(state): State<AppState>,
    Path(id): Path<u64>,
    Json(payload): Json<AddTriggerPayload>,
) -> RouteResult<Json<Value>> {
    let session = session(&state, id)?;
    let trigger_id = session
        .state
        .add_trigger(&payload.pattern, payload.is_regex)
        .map_err(RouteError::bad_request)?;
    Ok(Json(json!({ "id": trigger_id })))
}

async fn remove_trigger(
    State(state): State<AppState>,
    Path(id): Path<u64>,
    Json(payload): Json<IdPayload>,
) -> RouteResult<Json<Value>> {
    session(&state, id)?.state.remove_trigger(payload.id);
    Ok(Json(json!({ "ok": true })))
}

fn internal(message: String) -> RouteError {
    RouteError::new(axum::http::StatusCode::INTERNAL_SERVER_ERROR, message)
}

fn session(state: &AppState, id: u64) -> RouteResult<Arc<Session>> {
    state
        .watch
        .get(id)
        .ok_or_else(|| RouteError::not_found(format!("No watch session {id}")))
}

#[cfg(test)]
mod tests {
    use crate::daemon::app::router;
    use crate::daemon::app::tests::test_state;

    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use tower::ServiceExt;

    #[tokio::test]
    async fn creating_a_session_requires_the_token() {
        let app = router(test_state());
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/watch/sessions")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"project":"x","command":"id"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "an unauthenticated caller must not be able to run a command"
        );
    }

    #[tokio::test]
    async fn creating_a_session_rejects_an_unknown_project() {
        let app = router(test_state());
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/watch/sessions")
                    .header(header::AUTHORIZATION, "Bearer test-token")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"project":"nope","command":"id"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn unknown_sessions_are_404() {
        let app = router(test_state());
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/watch/sessions/9999")
                    .header(header::AUTHORIZATION, "Bearer test-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn triage_of_unknown_sessions_is_404() {
        let app = router(test_state());
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/watch/triage?a=9998&b=9999")
                    .header(header::AUTHORIZATION, "Bearer test-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    /// A session the last daemon was running comes back after a restart, with
    /// its lines and tags, marked interrupted, and new ids carry on past it.
    #[test]
    fn sessions_come_back_after_a_restart() {
        use super::{Sessions, WatchStore};
        use crate::daemon::watch_store::StoredSession;
        use crate::watch::{LogLine, RunStatus, Stream};

        let dir = std::env::temp_dir().join(format!("ciab_watch_restore_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = WatchStore::open_at(dir.clone()).unwrap();
        let now = chrono::Local::now().to_rfc3339();
        store
            .save_meta(&StoredSession {
                version: crate::daemon::watch_store::version(),
                id: 7,
                project: "p".into(),
                command: format!("restore-test-{}", std::process::id()),
                label: Some("dev server".into()),
                created_at: now.clone(),
                started_at: now,
                max_lines: 100,
                tags: vec!["flaky".into()],
                status: RunStatus::Running,
                next_seq: 3,
            })
            .unwrap();
        let line = |seq: u64, text: &str| LogLine {
            seq,
            ts: "t".into(),
            stream: Stream::Stdout,
            text: text.into(),
        };
        store
            .append_lines(7, &[line(1, "booting"), line(2, "listening")])
            .unwrap();

        let sessions = Sessions::restore(WatchStore::open_at(dir.clone()).unwrap(), 24);
        let session = sessions.get(7).expect("restored");
        assert!(!session.state.is_running());
        let summary = session.summary();
        assert_eq!(summary["tags"], serde_json::json!(["flaky"]));
        assert_eq!(summary["lines"], 2);
        let snapshot = session.state.state_json(0, 100);
        assert_eq!(snapshot["status"]["kind"], "interrupted");
        assert_eq!(snapshot["lines"][1]["text"], "listening");
        assert_eq!(sessions.next_id(), 8);

        // The interrupted status was written back, and discarding deletes it.
        let again = WatchStore::open_at(dir.clone()).unwrap().load_all(0);
        assert!(matches!(again[0].0.status, RunStatus::Interrupted));
        sessions.remove(7);
        assert!(
            WatchStore::open_at(dir.clone())
                .unwrap()
                .load_all(0)
                .is_empty()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn listing_sessions_starts_empty() {
        let app = router(test_state());
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/watch/sessions")
                    .header(header::AUTHORIZATION, "Bearer test-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(&body[..], b"[]");
    }
}

pub mod artifactory;
pub mod browse;
pub mod docker;
pub mod ecr;
pub mod nexus;
pub mod process;
#[cfg(unix)]
mod pty;
pub mod s3;

use crate::color;
use crate::config::{RegistryConfig, RegistryKind, infer_registry_kind};
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::Path;
use tokio::sync::mpsc::UnboundedSender;

/// A destination for command output lines.
///
/// Lines are always accumulated into `lines` (for error context and final
/// display). When `live` is set, each line is *also* forwarded immediately as
/// it is produced, so a watching UI (the run GUI / TUI) can show output while
/// a long-running process is still executing instead of only after it exits.
pub struct LogSink<'a> {
    lines: &'a mut Vec<String>,
    live: Option<UnboundedSender<String>>,
}

impl<'a> LogSink<'a> {
    /// A sink that accumulates and forwards each line to `live` as it arrives.
    pub fn streaming(lines: &'a mut Vec<String>, live: UnboundedSender<String>) -> Self {
        Self {
            lines,
            live: Some(live),
        }
    }

    /// A sink that only accumulates, for a caller that prints the lines itself.
    pub fn collecting(lines: &'a mut Vec<String>) -> Self {
        Self { lines, live: None }
    }

    /// Record one fully-formed log line, forwarding it live if wired.
    pub fn push(&mut self, line: String) {
        if let Some(tx) = &self.live {
            // A closed receiver just means the UI went away; keep accumulating.
            let _ = tx.send(line.clone());
        }
        self.lines.push(line);
    }

    /// Record one raw output line, collapsing carriage-return progress frames
    /// the same way [`push_output_lines`] does, and skipping blanks.
    fn push_raw(&mut self, raw_line: &str, prefix: &str) {
        if let Some(visible) = clean_line(raw_line) {
            self.push(format!("{prefix}{visible}"));
        }
    }
}

/// Reduce one newline-delimited output line to what a terminal would ultimately
/// display, trimmed, or `None` if that comes to nothing.
///
/// A progress bar is one line rewritten over and over, and there are two ways
/// tools do the rewriting. The old one is a carriage return. The other — vite,
/// esbuild, cargo, anything built on a modern terminal library — is to erase
/// the line and move the cursor back to column one with escape sequences, which
/// a `\r` split never sees. Miss those and every frame survives, so a
/// forty-second build arrives as a single line tens of thousands of characters
/// wide, and the one thing anybody wanted from it — the last frame — is at the
/// far end of it.
///
/// So the line is replayed: text accumulates, and anything that returns to the
/// start of the line or wipes it discards what came before. What's left is the
/// state a terminal would be showing when the newline arrived.
fn clean_line(line: &str) -> Option<String> {
    let visible = last_frame(line);
    let visible = visible.trim_end();
    if visible.is_empty() {
        None
    } else {
        Some(visible.to_string())
    }
}

/// The text a terminal would still be displaying at the end of `line`.
///
/// Only the sequences that *destroy* what precedes them are acted on — a
/// carriage return, a move to column one, and an erase covering the start of
/// the line. Everything else, colour included, is left exactly where it was:
/// this collapses progress frames, it does not strip formatting.
fn last_frame(line: &str) -> String {
    let mut kept = String::with_capacity(line.len());
    let mut rest = line;

    while let Some(at) = rest.find(['\r', '\u{1b}']) {
        let (before, from) = rest.split_at(at);
        kept.push_str(before);

        // `\r\n` is a line ending that got this far, not a rewrite.
        if let Some(after) = from.strip_prefix("\r\n") {
            kept.push('\n');
            rest = after;
            continue;
        }
        if let Some(after) = from.strip_prefix('\r') {
            kept.clear();
            rest = after;
            continue;
        }

        let Some(escape) = csi(from) else {
            // Not a CSI (or a truncated one): keep the byte and move on rather
            // than dropping output nobody asked us to interpret.
            kept.push_str(&from[..1]);
            rest = &from[1..];
            continue;
        };

        if escape.wipes_line_start() {
            kept.clear();
        } else {
            kept.push_str(escape.text);
        }
        rest = &from[escape.text.len()..];
    }

    kept.push_str(rest);
    kept
}

/// One CSI escape at the front of a string: `ESC [ params intermediates final`.
struct Csi<'a> {
    /// The whole sequence, as written.
    text: &'a str,
    params: &'a str,
    final_byte: u8,
}

impl Csi<'_> {
    /// Whether a terminal acting on this would destroy the start of the line.
    fn wipes_line_start(&self) -> bool {
        match self.final_byte {
            // Cursor to an absolute column: only column one (the default)
            // starts the line over. `ESC[40G` is a tool laying out a table.
            b'G' | b'`' => matches!(self.params, "" | "0" | "1"),
            // Erase in line: 1 clears to the cursor, 2 clears all of it.
            // 0 (the default) clears to the *end* and leaves the start alone.
            b'K' => matches!(self.params, "1" | "2"),
            _ => false,
        }
    }
}

/// Parse a CSI sequence at the start of `s`, if there is a complete one.
fn csi(s: &str) -> Option<Csi<'_>> {
    let body = s.strip_prefix("\u{1b}[")?;
    let params_len = body
        .bytes()
        .take_while(|b| matches!(b, 0x30..=0x3f))
        .count();
    let intermediates = body[params_len..]
        .bytes()
        .take_while(|b| matches!(b, 0x20..=0x2f))
        .count();
    let final_byte = *body.as_bytes().get(params_len + intermediates)?;
    if !(0x40..=0x7e).contains(&final_byte) {
        return None;
    }
    let len = "\u{1b}[".len() + params_len + intermediates + 1;
    Some(Csi {
        text: &s[..len],
        params: &body[..params_len],
        final_byte,
    })
}

/// How long a command's output is still read after the command itself exits.
///
/// Long enough for whatever it wrote last to arrive; past it, whatever still
/// holds the pipes open is something the command started in the background.
const AFTER_EXIT: std::time::Duration = std::time::Duration::from_secs(1);

/// Drive a spawned child to completion, streaming its stdout and stderr into
/// `sink` line-by-line as they are produced. Reading both pipes concurrently
/// avoids a deadlock where a child blocks writing to a full stderr pipe while we
/// only drain stdout.
///
/// The command is over when the child exits, not when its pipes close. A step
/// that starts something in the background — `server &`, `nohup … &` — leaves
/// that process holding the pipes it inherited, and waiting for them to close
/// would hold the step (and its run, and its run slot) open for as long as the
/// background process lives. So once the child has exited, its output is read
/// for [`AFTER_EXIT`] more and then left to a task that drains it, which keeps
/// the background process from dying of a closed pipe the next time it writes.
async fn stream_child_output(
    mut child: tokio::process::Child,
    // What it prints to instead of its pipes, for a command with a terminal.
    terminal: Option<Terminal>,
    cmd: &str,
    sink: &mut LogSink<'_>,
) -> Result<std::process::ExitStatus> {
    use process::{Pipe, read_pipe};

    // One reader per pipe, each forwarding lines as they complete — and an
    // unfinished one, a prompt, once the command goes quiet. They keep reading
    // after this returns, which is what drains a background process's output.
    let (tx, mut lines) = tokio::sync::mpsc::unbounded_channel();
    if let Some(out) = child.stdout.take() {
        tokio::spawn(read_pipe(out, Pipe::Out, tx.clone()));
    }
    if let Some(err) = child.stderr.take() {
        tokio::spawn(read_pipe(err, Pipe::Err, tx.clone()));
    }
    #[cfg(unix)]
    if let Some(terminal) = terminal {
        tokio::spawn(read_pipe(terminal, Pipe::Out, tx.clone()));
    }
    #[cfg(not(unix))]
    let _ = terminal;
    drop(tx);

    let pid = child.id();
    let started = std::time::Instant::now();
    tracing::debug!(pid, "started `{cmd}`");

    let mut status = None;
    let mut open = true;
    let after_exit = tokio::time::sleep(std::time::Duration::MAX);
    tokio::pin!(after_exit);
    // Under `--debug`, a command that goes quiet is described — its processes,
    // and what each is blocked on — so a hang leaves something to read.
    let watching = tracing::enabled!(tracing::Level::DEBUG);
    let quiet = tokio::time::sleep(process::QUIET_NOTE);
    tokio::pin!(quiet);
    let mut last_output = std::time::Instant::now();

    loop {
        if !open && let Some(status) = status {
            return Ok(status);
        }
        tokio::select! {
            line = lines.recv(), if open => match line {
                Some((pipe, line)) => {
                    last_output = std::time::Instant::now();
                    if watching {
                        quiet.as_mut().reset(tokio::time::Instant::now() + process::QUIET_NOTE);
                    }
                    let prefix = match pipe {
                        Pipe::Out => "",
                        Pipe::Err => "[stderr] ",
                    };
                    sink.push_raw(&line, prefix);
                }
                None => open = false,
            },
            res = child.wait(), if status.is_none() => {
                let done = res?;
                tracing::debug!(
                    pid,
                    "`{cmd}` exited ({done}) after {}",
                    crate::runner::elapsed(started.elapsed())
                );
                status = Some(done);
                after_exit
                    .as_mut()
                    .reset(tokio::time::Instant::now() + AFTER_EXIT);
            }
            () = &mut after_exit, if status.is_some() => break,
            () = &mut quiet, if watching && status.is_none() => {
                tracing::debug!(
                    "{}",
                    process::describe_quiet(pid, last_output.elapsed(), cmd)
                );
                quiet.as_mut().reset(tokio::time::Instant::now() + process::QUIET_NOTE);
            }
        }
    }

    tracing::debug!(
        pid,
        "`{cmd}` left something running that still holds its output"
    );
    sink.push(
        "(a process this command started in the background is still running; \
         not waiting for it)"
            .to_string(),
    );
    Ok(status.expect("only reached once the child has exited"))
}

/// Our end of a command's terminal, where there are such things.
#[cfg(unix)]
type Terminal = pty::Output;
#[cfg(not(unix))]
type Terminal = std::convert::Infallible;

/// Shared options for a registry operation.
pub struct RegistryOpOptions<'a> {
    pub registry_name: &'a str,
    pub registry_config: &'a RegistryConfig,
    pub local_path: &'a Path,
    pub remote_path: &'a str,
    /// Docker/ECR only: the local image reference to retag to the remote target
    /// before pushing (see [`crate::config::SimpleRecipe::local_image`]).
    pub local_image: Option<&'a str>,
    pub env_vars: &'a HashMap<String, String>,
    pub dry_run: bool,
    pub container_cmd: &'a str,
}

/// Perform the main push (upload/publish) action for a registry.
///
/// Authentication is handled separately by the pipeline's `login` stage, so
/// this only performs the transfer itself.
pub async fn push(opts: &RegistryOpOptions<'_>, log: &mut Vec<String>) -> Result<()> {
    match infer_registry_kind(opts.registry_name, opts.registry_config) {
        RegistryKind::Nexus | RegistryKind::Generic => nexus::push(opts, log).await,
        RegistryKind::S3 => s3::push(opts, log).await,
        RegistryKind::Artifactory => artifactory::push(opts, log).await,
        RegistryKind::Docker => docker::push(opts, log).await,
        RegistryKind::Ecr => ecr::push(opts, log).await,
    }
}

/// Perform the main pull (download) action for a registry.
pub async fn pull(opts: &RegistryOpOptions<'_>, log: &mut Vec<String>) -> Result<()> {
    match infer_registry_kind(opts.registry_name, opts.registry_config) {
        RegistryKind::Nexus | RegistryKind::Generic => nexus::pull(opts, log).await,
        RegistryKind::S3 => s3::pull(opts, log).await,
        RegistryKind::Artifactory => artifactory::pull(opts, log).await,
        RegistryKind::Docker => docker::pull(opts, log).await,
        RegistryKind::Ecr => ecr::pull(opts, log).await,
    }
}

/// Best-effort check for whether the artifact at `opts.remote_path` already
/// exists in the registry.
///
/// Returns `Ok(Some(true|false))` for registries we can cheaply probe over HTTP
/// (Nexus / Artifactory / generic), and `Ok(None)` for kinds we can't (Docker,
/// ECR, S3) — signalling the caller to skip any commit-fallback logic for them.
pub async fn exists(opts: &RegistryOpOptions<'_>) -> Result<Option<bool>> {
    match infer_registry_kind(opts.registry_name, opts.registry_config) {
        // Only raw Nexus repos expose a stable per-artifact URL to probe; npm and
        // pypi resolve by package name+version, so we can't cheaply HEAD them.
        RegistryKind::Nexus
            if opts.registry_config.nexus_format()? != crate::config::NexusFormat::Raw =>
        {
            Ok(None)
        }
        // A folder has no URL of its own in Nexus, so a directory artifact only
        // shows up in its search.
        RegistryKind::Nexus => Ok(Some(
            http_exists(opts).await? || nexus::folder_exists(opts).await?,
        )),
        RegistryKind::Artifactory | RegistryKind::Generic => Ok(Some(http_exists(opts).await?)),
        _ => Ok(None),
    }
}

/// HEAD the artifact URL to see whether it exists (2xx → yes, 404 → no).
async fn http_exists(opts: &RegistryOpOptions<'_>) -> Result<bool> {
    // For plain Artifactory/Generic registries (no `repository`/`base_path`),
    // this reduces to `<url>/<remote_path>`, matching the transfer URL.
    let url = opts.registry_config.nexus_object_url(opts.remote_path);
    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(!opts.registry_config.tls_verify)
        .build()?;
    let mut req = client.head(&url);
    if let Some((user, pass)) = registry_credentials(opts.registry_name, opts.env_vars) {
        req = req.basic_auth(user, Some(pass));
    }
    let resp = req
        .send()
        .await
        .with_context(|| format!("HEAD {url} failed"))?;
    tracing::debug!(%url, status = %resp.status(), "existence probe");
    Ok(resp.status().is_success())
}

/// Environment-variable key suffix for a registry's credentials, e.g. the
/// registry named `nexus` yields `NEXUS`, used in `CIABATTA_NEXUS_USER` /
/// `CIABATTA_NEXUS_PASS`.
fn cred_key(registry_name: &str) -> String {
    registry_name
        .to_uppercase()
        .replace(|c: char| !c.is_ascii_alphanumeric(), "_")
}

/// Resolve `CIABATTA_<REGISTRY>_USER` / `CIABATTA_<REGISTRY>_PASS` for a
/// registry, if both are present in the environment.
pub fn registry_credentials(
    registry_name: &str,
    env_vars: &HashMap<String, String>,
) -> Option<(String, String)> {
    let key = cred_key(registry_name);
    let user = env_vars.get(&format!("CIABATTA_{key}_USER"))?.clone();
    let pass = env_vars.get(&format!("CIABATTA_{key}_PASS"))?.clone();
    Some((user, pass))
}

/// One environment variable a registry transfer reads, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryEnv {
    pub key: String,
    /// What it's for, in the words the graph puts next to it.
    pub purpose: String,
    /// Whether the transfer goes ahead without it — unauthenticated, or with
    /// credentials found some other way — rather than failing.
    pub optional: bool,
}

/// The environment variables a transfer through `registry_name` reads.
///
/// These are what decides whether a push works, and none of them appear in the
/// workflow file: the credentials are looked up by a name derived from the
/// registry's, and the AWS kinds read the AWS SDK's own variables. So a push
/// step could fail on a missing variable that nothing on screen mentioned.
/// Listing them here, beside [`registry_credentials`] and [`default_login`]
/// which read them, keeps the list from drifting away from the code.
///
/// `env` is consulted only to tell which of the AWS credential routes is in
/// use, so a run on a profile isn't shown as missing access keys.
pub fn credential_env(
    registry_name: &str,
    registry_config: Option<&RegistryConfig>,
    env: &HashMap<String, String>,
) -> Vec<RegistryEnv> {
    let kind = match registry_config {
        Some(config) => infer_registry_kind(registry_name, config),
        None => RegistryKind::from(registry_name),
    };
    // A registry that declares `needs_auth` fails without its credentials;
    // otherwise they're applied if present.
    let optional = !registry_config.is_some_and(|c| c.needs_auth);
    let var = |key: String, purpose: String, optional: bool| RegistryEnv {
        key,
        purpose,
        optional,
    };
    let set = |key: &str| env.get(key).is_some_and(|v| !v.trim().is_empty());

    match kind {
        RegistryKind::Nexus
        | RegistryKind::Artifactory
        | RegistryKind::Generic
        | RegistryKind::Docker => {
            let key = cred_key(registry_name);
            let how = if kind == RegistryKind::Docker {
                "docker login"
            } else {
                "HTTP basic auth"
            };
            vec![
                var(
                    format!("CIABATTA_{key}_USER"),
                    format!("{how} user for registry '{registry_name}'"),
                    optional,
                ),
                var(
                    format!("CIABATTA_{key}_PASS"),
                    format!("{how} password for registry '{registry_name}'"),
                    optional,
                ),
            ]
        }
        RegistryKind::S3 | RegistryKind::Ecr => {
            // The AWS credential chain: a named profile, or keys in the
            // environment. Neither is strictly required — an instance role or
            // SSO session also works — so both are shown as optional, and only
            // the route actually in use is shown at all.
            let mut vars = Vec::new();
            let purpose = |what: &str| format!("AWS {what} for registry '{registry_name}'");
            if set("AWS_PROFILE") {
                vars.push(var("AWS_PROFILE".into(), purpose("profile"), true));
            } else {
                vars.push(var("AWS_ACCESS_KEY_ID".into(), purpose("access key"), true));
                vars.push(var(
                    "AWS_SECRET_ACCESS_KEY".into(),
                    purpose("secret key"),
                    true,
                ));
                if set("AWS_SESSION_TOKEN") {
                    vars.push(var(
                        "AWS_SESSION_TOKEN".into(),
                        purpose("session token"),
                        true,
                    ));
                }
            }
            let region = if !set("AWS_REGION") && set("AWS_DEFAULT_REGION") {
                "AWS_DEFAULT_REGION"
            } else {
                "AWS_REGION"
            };
            vars.push(var(region.into(), purpose("region"), true));
            vars
        }
    }
}

/// The default `login` stage: used when a workflow defines neither a `login`
/// override nor a registry `login_script`.
///
/// Credentials come from `CIABATTA_<REGISTRY>_USER` / `_PASS`:
///   - Nexus / Artifactory: applied as HTTP basic auth at request time, so here
///     we only report whether they're present.
///   - Docker: `docker login` with the credentials.
///   - ECR: `aws ecr get-login-password` auto-login.
///   - S3: defers to the standard AWS credential chain.
///
/// Returns `Ok(true)` if it performed a login action, `Ok(false)` if there was
/// nothing to do.
pub async fn default_login(opts: &RegistryOpOptions<'_>, log: &mut Vec<String>) -> Result<bool> {
    let key = cred_key(opts.registry_name);
    match infer_registry_kind(opts.registry_name, opts.registry_config) {
        RegistryKind::Nexus | RegistryKind::Artifactory | RegistryKind::Generic => {
            if registry_credentials(opts.registry_name, opts.env_vars).is_some() {
                log.push(format!(
                    "Using CIABATTA_{key}_USER / CIABATTA_{key}_PASS for HTTP basic auth"
                ));
                Ok(true)
            } else {
                log.push(format!(
                    "No credentials set (CIABATTA_{key}_USER / CIABATTA_{key}_PASS); \
                     proceeding unauthenticated"
                ));
                Ok(false)
            }
        }
        RegistryKind::Docker => docker_login(opts, log).await,
        RegistryKind::Ecr => {
            ecr::ecr_login(opts, log).await?;
            Ok(true)
        }
        RegistryKind::S3 => {
            log.push(
                "S3 uses the standard AWS credential chain (AWS_ACCESS_KEY_ID, …); \
                 no ciabatta login performed"
                    .to_string(),
            );
            Ok(false)
        }
    }
}

/// `docker login <host> -u <user> --password-stdin` using the registry's
/// `CIABATTA_<REGISTRY>_USER` / `_PASS` credentials.
async fn docker_login(opts: &RegistryOpOptions<'_>, log: &mut Vec<String>) -> Result<bool> {
    let key = cred_key(opts.registry_name);
    let Some((user, pass)) = registry_credentials(opts.registry_name, opts.env_vars) else {
        log.push(format!(
            "No credentials set (CIABATTA_{key}_USER / CIABATTA_{key}_PASS); skipping docker login"
        ));
        return Ok(false);
    };

    let host = opts
        .registry_config
        .url
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/');

    log.push(format!("docker login {host} as {user}"));
    if opts.dry_run {
        log.push(format!(
            "[dry-run] would run: {} login {host} -u {user} --password-stdin",
            opts.container_cmd
        ));
        return Ok(true);
    }

    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;
    use tokio::process::Command;

    let mut child = Command::new(opts.container_cmd)
        .args(["login", host, "-u", &user, "--password-stdin"])
        .envs(opts.env_vars)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("Failed to spawn {} login", opts.container_cmd))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(pass.as_bytes()).await?;
    }
    let out = child.wait_with_output().await?;
    push_output_lines(log, &out.stdout, "");
    if !out.status.success() {
        anyhow::bail!(
            "docker login to {host} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(true)
}

/// `<container> tag <from> <to>` — retag a local image to another reference.
///
/// Used by the Docker/ECR push (retag a locally-built image to its remote
/// repository reference before pushing) and pull (retag the pulled remote image
/// back to the workflow's local name).
pub(super) async fn tag_image(
    opts: &RegistryOpOptions<'_>,
    from: &str,
    to: &str,
    log: &mut Vec<String>,
) -> Result<()> {
    log.push(format!("Docker tag: {from} -> {to}"));
    if opts.dry_run {
        log.push(format!(
            "[dry-run] would run: {} tag {from} {to}",
            opts.container_cmd
        ));
        return Ok(());
    }
    run_command(opts.container_cmd, &["tag", from, to], opts.env_vars, log).await
}

/// Run an arbitrary shell command (`sh -e -c <cmd>`; Git Bash on Windows, see
/// [`crate::shell`]) from `cwd`, with the given
/// environment variables injected. Used by the stage-override mechanism.
///
/// The shell runs with `errexit`: a multi-line `run:` stops at the first line
/// that fails, and the step fails with it, rather than carrying on and
/// reporting whatever the last line happened to exit with. A line that is
/// allowed to fail says so itself (`cmd || true`).
pub async fn run_shell_command(
    cmd: &str,
    cwd: &Path,
    env_vars: &HashMap<String, String>,
    sink: &mut LogSink<'_>,
) -> Result<()> {
    run_shell_command_opts(cmd, cwd, env_vars, Spawn::default(), sink).await
}

/// How a command is started.
#[derive(Debug, Clone, Copy, Default)]
pub struct Spawn {
    /// Take the command, and everything it started, down with the future.
    pub kill_on_drop: bool,
    /// Give it a terminal to print to, not a pipe (`tty: true`). See [`pty`].
    pub tty: bool,
}

/// [`run_shell_command`], plus control over how the command is started, and
/// what happens to it when the returned future is dropped.
///
/// `kill_on_drop` matters for the two ways a run can walk away from a command
/// that is still going: a step whose `timeout` expired, and a background task
/// aborted when the graph finishes. In both cases the
/// process tree has to go with it, so the command is spawned into its own
/// process group and the whole group is signalled — see [`ProcessGroup`].
pub async fn run_shell_command_opts(
    cmd: &str,
    cwd: &Path,
    env_vars: &HashMap<String, String>,
    Spawn { kill_on_drop, tty }: Spawn,
    sink: &mut LogSink<'_>,
) -> Result<()> {
    use std::process::Stdio;
    use tokio::process::Command;

    let shell = crate::shell::program()?;
    let mut command = Command::new(&shell);
    // The command's stdout is a pipe, so it will assume nobody is watching and
    // turn colour off. Tell it otherwise — before `envs`, so a step that asked
    // for plain output keeps it.
    color::request(&mut command);
    // Likewise a runtime that buffers a pipe in blocks: asked not to, so its
    // lines arrive when they're printed. See [`process`].
    process::unbuffer(&mut command);
    command
        .arg("-e")
        .arg("-c")
        .arg(cmd)
        .current_dir(cwd)
        .envs(env_vars)
        .stdin(process::stdin())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some((key, path)) = crate::shell::child_path(&shell, env_vars) {
        command.env(key, path);
    }

    #[cfg(unix)]
    let terminal = match tty {
        true => {
            let (ours, theirs) = pty::open().context("Failed to open a terminal for the step")?;
            command.stdout(theirs.try_clone()?).stderr(theirs);
            // What it may draw with, whatever ciabatta's own is. Seeing a terminal, it
            // would use colour even in a run that shows none: some tools go by
            // `NO_COLOR`, others only by the kind of terminal.
            let plain = !color::enabled() && !env_vars.contains_key("FORCE_COLOR");
            let term = env_vars.get("TERM").map(String::as_str);
            if plain {
                command.env("NO_COLOR", "1").env("TERM", "dumb");
            } else if matches!(term, None | Some("" | "dumb")) {
                command.env("TERM", "xterm-256color");
            }
            Some(ours)
        }
        false => None,
    };
    #[cfg(not(unix))]
    let terminal = None;
    #[cfg(not(unix))]
    if tty {
        sink.push(
            "note: `tty: true` has no effect on this system; running without a terminal"
                .to_string(),
        );
    }

    // Tokio's `kill_on_drop` signals only the pid it spawned, which is never
    // enough on its own — see [`ProcessGroup`]. On Windows it's actively
    // harmful: `taskkill /T` finds the tree by walking parent pids, so
    // terminating the shell first orphans everything under it and leaves
    // nothing to walk. There, `ProcessGroup` does the killing by itself.
    #[cfg(not(windows))]
    command.kill_on_drop(kill_on_drop);

    // Lead a new process group, so abandoning the command can take everything
    // it spawned with it rather than just the shell.
    #[cfg(unix)]
    if tty {
        // A new session leads a new group too. It also leaves our own terminal
        // behind, so a tool that has one to print to doesn't go on to read
        // keys from ours.
        // SAFETY: `setsid` is async-signal-safe, and it is the only call made
        // between fork and exec.
        unsafe {
            command.pre_exec(|| match libc::setsid() {
                -1 => Err(std::io::Error::last_os_error()),
                _ => Ok(()),
            });
        }
    } else if kill_on_drop {
        command.process_group(0);
    }

    let child = command.spawn().with_context(|| {
        format!(
            "Failed to start the shell ({}) for command: {cmd}",
            shell.display()
        )
    })?;

    // It holds the command's end of the terminal, which has to be closed for
    // ours to see the end of the output.
    drop(command);

    // What the scheduler measures to tell a step that is working from one that
    // is up and waiting.
    let _following = crate::run::idle::started(child.id());
    let group = ProcessGroup::new(child.id(), kill_on_drop);
    let status = stream_child_output(child, terminal, cmd, sink).await?;
    // Reaped normally: the pid is free to be reused, so stop tracking it.
    group.disarm();

    if !status.success() {
        anyhow::bail!("Command failed (exit {:?}): {}", status.code(), cmd);
    }
    Ok(())
}

/// Kills a command's entire process group if it is dropped while still armed.
///
/// Tokio's `kill_on_drop` signals only the process it spawned. That process is
/// `sh`, which forks rather than execs for anything non-trivial, so a step's
/// real work — the compiler, the dev server — would survive being "killed" and
/// keep running long after ciabatta exited. Spawning into a fresh process group
/// and signalling the group is what actually stops it.
///
/// Windows has no process groups, and the gap is worse there rather than
/// better: the shell is Git Bash, whose `bin\bash.exe` runs the script in a
/// `bash` child of its own. Terminating the pid we hold leaves that `bash` — and the dev server or
/// compiler under it — running. Because the survivors inherited the stdout and
/// stderr pipe handles, the read end never reaches EOF either, so anything
/// still reading the abandoned command's output waits forever. `taskkill /T`
/// takes the whole tree and closes the pipes with it.
struct ProcessGroup {
    /// `None` once disarmed, or when there was nothing to track.
    pid: Option<u32>,
}

impl ProcessGroup {
    fn new(pid: Option<u32>, armed: bool) -> Self {
        Self {
            pid: if armed { pid } else { None },
        }
    }

    /// Stop tracking: the command finished and was reaped, so its pid may
    /// already belong to something else.
    fn disarm(mut self) {
        self.pid = None;
    }
}

impl Drop for ProcessGroup {
    fn drop(&mut self) {
        let Some(pid) = self.pid.take() else {
            return;
        };
        #[cfg(unix)]
        // SAFETY: `killpg` on a pid we spawned as a group leader and have not
        // yet reaped. A failure (the group is already gone) is nothing to act
        // on, which is why the result is discarded.
        unsafe {
            libc::killpg(pid as libc::pid_t, libc::SIGKILL);
        }
        #[cfg(windows)]
        {
            // `/T` is the whole point: it walks the tree from this pid and
            // takes the Git Bash shell, the `bash` under it, and whatever that
            // started. Waited on rather than fired and forgotten, so that by
            // the time this returns the pipes really are closed — a reader
            // parked on them is exactly what we're here to release. A failure
            // means the tree is already gone, which is the outcome we wanted.
            let _ = std::process::Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
        #[cfg(not(any(unix, windows)))]
        let _ = pid;
    }
}

/// Append captured command output to `log`, collapsing carriage-return
/// overwrites.
///
/// Tools like `aws s3 cp` draw a progress bar by rewriting the same line with
/// `\r` and no trailing newline. Rust's `str::lines()` splits only on `\n`, so
/// all those frames would otherwise arrive as one entry full of embedded `\r`s,
/// which the TUI then hands to the terminal and gets a garbled overwrite. For
/// each newline-delimited line we keep only the text after the final `\r` — the
/// state a terminal would ultimately display — dropping any empty result so a
/// bare trailing `\r` doesn't add a blank line.
pub fn push_output_lines(log: &mut Vec<String>, raw: &[u8], prefix: &str) {
    for line in String::from_utf8_lossy(raw).lines() {
        if let Some(visible) = clean_line(line) {
            log.push(format!("{prefix}{visible}"));
        }
    }
}

/// Helper: stream a command, collecting output lines into `log`.
pub async fn run_command(
    program: &str,
    args: &[&str],
    env_vars: &HashMap<String, String>,
    log: &mut Vec<String>,
) -> Result<()> {
    use std::process::Stdio;
    use tokio::process::Command;

    log.push(format!("+ {} {}", program, args.join(" ")));

    let output = Command::new(program)
        .args(args)
        .envs(env_vars)
        .stdin(process::stdin())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await?;

    push_output_lines(log, &output.stdout, "");
    push_output_lines(log, &output.stderr, "[stderr] ");

    if !output.status.success() {
        anyhow::bail!(
            "Command '{} {}' failed with exit code {:?}",
            program,
            args.join(" "),
            output.status.code()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    async fn printed(cmd: &str, tty: bool) -> Vec<String> {
        let mut lines = Vec::new();
        let mut sink = LogSink::collecting(&mut lines);
        let spawn = Spawn {
            kill_on_drop: true,
            tty,
        };
        tokio::time::timeout(
            std::time::Duration::from_secs(30),
            run_shell_command_opts(cmd, Path::new("."), &HashMap::new(), spawn, &mut sink),
        )
        .await
        .expect("the command should finish")
        .unwrap();
        lines
    }

    /// `tty: true` is what a tool checking for a terminal sees, on both of its
    /// outputs; its input is still empty, so asking a question can't hang.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_step_with_a_terminal_prints_to_one() {
        let check = "[ -t 1 ] && [ -t 2 ] && echo terminal || echo pipe; \
                     read answer || echo no keys; echo oops >&2";
        assert_eq!(
            printed(check, true).await,
            vec!["terminal", "no keys", "oops"]
        );
        assert_eq!(
            printed(check, false).await[..2],
            ["pipe".to_string(), "no keys".to_string()]
        );
    }

    /// Everything printed arrives, up to the last line before the exit.
    #[cfg(unix)]
    #[tokio::test]
    async fn nothing_printed_to_a_terminal_is_lost() {
        let cmd = "i=0; while [ $i -lt 5000 ]; do i=$((i+1)); echo \"line $i\"; done";
        let lines = printed(cmd, true).await;
        assert_eq!(lines.len(), 5000);
        assert_eq!(lines.last().unwrap(), "line 5000");
    }

    #[tokio::test]
    async fn run_shell_command_streams_lines_before_exit() {
        // A command that prints, pauses, then prints again. The first line must
        // reach the live channel well before the whole command finishes —
        // otherwise the run GUI would sit at "(no output yet)" until exit.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let env = HashMap::new();
        let cwd = Path::new(".");

        let runner = tokio::spawn(async move {
            let mut lines = Vec::new();
            {
                let mut sink = LogSink::streaming(&mut lines, tx);
                run_shell_command("echo first; sleep 1.5; echo second", cwd, &env, &mut sink)
                    .await
                    .unwrap();
            }
            (lines, std::time::Instant::now())
        });

        // Measured from when the first line *arrives* to when the command
        // *ends*, not from when it was spawned: starting a shell can take
        // hundreds of milliseconds on a loaded CI runner (this used to allow
        // 250ms from spawn, and failed on Windows when bash was slow to start).
        // Streamed, the first line lands ~1.5s before the end; buffered until
        // exit, the two would be all but simultaneous.
        let first = tokio::time::timeout(std::time::Duration::from_secs(30), rx.recv())
            .await
            .expect("the command should print within 30s")
            .expect("live channel stays open while the command runs");
        let first_at = std::time::Instant::now();
        assert_eq!(first, "first");

        let (all, finished_at) = runner.await.unwrap();
        assert_eq!(all, vec!["first".to_string(), "second".to_string()]);
        let lead = finished_at.duration_since(first_at);
        assert!(
            lead >= std::time::Duration::from_millis(1000),
            "the first line arrived only {lead:?} before the command finished — it was \
             buffered until exit rather than streamed"
        );
    }

    #[tokio::test]
    async fn a_command_ends_when_it_exits_not_when_its_background_jobs_do() {
        // The background `sleep` inherits stdout and keeps it open. The step —
        // and the run slot behind it — used to wait the full 30s for it.
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let mut lines = Vec::new();
        let started = std::time::Instant::now();
        {
            let mut sink = LogSink::streaming(&mut lines, tx);
            run_shell_command(
                "sleep 30 & echo started",
                Path::new("."),
                &HashMap::new(),
                &mut sink,
            )
            .await
            .unwrap();
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(15),
            "waited {:?} on a background job",
            started.elapsed()
        );
        assert_eq!(lines[0], "started");
        assert!(lines[1].contains("still running"), "{lines:?}");
    }

    #[tokio::test]
    async fn a_failing_line_stops_a_multi_line_command() {
        // The last line succeeds; without errexit that success would be the
        // command's exit status and the failure above it would be swallowed.
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let mut lines = Vec::new();
        let result = {
            let mut sink = LogSink::streaming(&mut lines, tx);
            run_shell_command(
                "echo before\nfalse\necho after",
                Path::new("."),
                &HashMap::new(),
                &mut sink,
            )
            .await
        };
        assert!(result.is_err(), "the command should have failed: {lines:?}");
        assert!(lines.iter().any(|l| l == "before"), "{lines:?}");
        assert!(
            !lines.iter().any(|l| l == "after"),
            "ran past the failure: {lines:?}"
        );
    }

    #[tokio::test]
    async fn a_line_can_opt_out_of_failing_the_command() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let mut lines = Vec::new();
        {
            let mut sink = LogSink::streaming(&mut lines, tx);
            run_shell_command(
                "false || true\necho after",
                Path::new("."),
                &HashMap::new(),
                &mut sink,
            )
            .await
            .unwrap();
        }
        assert!(lines.iter().any(|l| l == "after"), "{lines:?}");
    }

    #[test]
    fn cred_key_uppercases_and_sanitizes() {
        assert_eq!(cred_key("nexus"), "NEXUS");
        assert_eq!(cred_key("my-registry"), "MY_REGISTRY");
        assert_eq!(cred_key("ecr.prod"), "ECR_PROD");
    }

    #[test]
    fn credentials_resolved_by_registry_name() {
        let mut env = HashMap::new();
        env.insert("CIABATTA_NEXUS_USER".to_string(), "u".to_string());
        env.insert("CIABATTA_NEXUS_PASS".to_string(), "p".to_string());

        assert_eq!(
            registry_credentials("nexus", &env),
            Some(("u".to_string(), "p".to_string()))
        );
        // Different registry name → no credentials.
        assert_eq!(registry_credentials("docker", &env), None);
    }

    #[test]
    fn push_output_lines_collapses_carriage_return_progress() {
        let mut log = Vec::new();
        // A typical `aws s3 cp` progress stream: many `\r`-overwritten frames on
        // one line, then a final newline-terminated status.
        let raw = b"Completed 1.0 MiB/2.0 MiB\rCompleted 1.5 MiB/2.0 MiB\rCompleted 2.0 MiB/2.0 MiB\nupload: ./a to s3://b/a\n";
        push_output_lines(&mut log, raw, "");
        assert_eq!(
            log,
            vec![
                "Completed 2.0 MiB/2.0 MiB".to_string(),
                "upload: ./a to s3://b/a".to_string(),
            ]
        );
    }

    /// The modern spelling of a progress bar: erase the line, jump to column
    /// one, draw the next frame. `vite`, `esbuild` and `cargo` all do this, and
    /// missing it turns a whole build into one line thousands of characters
    /// wide with the answer buried at the end.
    #[test]
    fn push_output_lines_collapses_cursor_drawn_progress() {
        let mut log = Vec::new();
        let raw = concat!(
            "transforming (1) index.html",
            "\u{1b}[2K\u{1b}[1G",
            "transforming (94) react/index.js",
            "\u{1b}[2K\u{1b}[1G",
            "\u{1b}[32m✓\u{1b}[39m 1300 modules transformed.\n",
        );
        push_output_lines(&mut log, raw.as_bytes(), "");
        assert_eq!(
            log,
            vec!["\u{1b}[32m✓\u{1b}[39m 1300 modules transformed.".to_string()],
            "only the last frame survives — and its colours survive with it"
        );
    }

    /// Collapsing frames must not become stripping formatting: the escapes that
    /// paint are exactly what the run view is being asked to render.
    #[test]
    fn colour_escapes_are_carried_through_untouched() {
        let mut log = Vec::new();
        push_output_lines(&mut log, "\u{1b}[36mvite v5\u{1b}[39m\n".as_bytes(), "");
        assert_eq!(log, vec!["\u{1b}[36mvite v5\u{1b}[39m".to_string()]);
    }

    /// Only the erases and moves that destroy the start of the line count. A
    /// tool laying a line out in columns, or clearing to the end of it, is not
    /// starting over.
    #[test]
    fn cursor_moves_that_keep_the_line_are_left_alone() {
        assert_eq!(
            clean_line("name\u{1b}[40Gvalue").as_deref(),
            Some("name\u{1b}[40Gvalue"),
            "a jump to column 40 is a table, not a rewrite"
        );
        assert_eq!(
            clean_line("kept\u{1b}[0Kgone-to-the-right").as_deref(),
            Some("kept\u{1b}[0Kgone-to-the-right"),
            "erase-to-end leaves everything before the cursor"
        );
        assert_eq!(
            clean_line("dropped\u{1b}[1Kkept").as_deref(),
            Some("kept"),
            "erase-to-cursor wipes the start of the line"
        );

        // A truncated escape at the end of a chunk must not eat the output.
        assert_eq!(
            clean_line("still here\u{1b}[").as_deref(),
            Some("still here\u{1b}[")
        );
    }

    #[test]
    fn push_output_lines_applies_prefix_and_skips_blanks() {
        let mut log = Vec::new();
        // A bare trailing `\r` (cursor reset with no content) shouldn't add a line.
        push_output_lines(&mut log, b"warn: slow\n\r", "[stderr] ");
        assert_eq!(log, vec!["[stderr] warn: slow".to_string()]);
    }

    #[test]
    fn credentials_require_both_user_and_pass() {
        let mut env = HashMap::new();
        env.insert("CIABATTA_NEXUS_USER".to_string(), "u".to_string());
        assert_eq!(registry_credentials("nexus", &env), None);
    }
}

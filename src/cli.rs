use clap::{Args, Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(
    name = "ciabatta",
    about = "Monorepo orchestration and artifact publishing 🍞",
    version,
    // Any subcommand ciabatta doesn't define is taken as a workflow name, so
    // `ciabatta build` runs the monorepo's `build` workflow. See
    // [`Commands::External`].
    allow_external_subcommands = true,
    after_help = "Any name that isn't a command above is a workflow: `ciabatta build`, \
                  `ciabatta test`, `ciabatta lint`. It runs that workflow across every \
                  sub-workspace that defines one, in dependency order.\n\n  \
                  ciabatta list            what workflows exist, and who owns them\n  \
                  ciabatta build --graph   show the graph without running it"
)]
pub struct Cli {
    /// Enable debug logging to stderr. Can also be enabled by setting the
    /// CIABATTA_DEBUG environment variable (to any non-empty value other than
    /// "0"/"false"). For finer control, set CIABATTA_LOG (e.g. `ciabatta=trace`).
    #[arg(long, global = true)]
    pub debug: bool,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Tell the daemon about this workspace, so the web app can see it.
    ///
    /// Every web-facing command registers the directory it was run in, so you
    /// rarely need this — but a checkout nobody has run anything in yet won't
    /// appear in the project switcher until something says it exists. `init`
    /// registers for you; this is how you do it for a checkout that already
    /// had a config, or from a script.
    Register {
        /// Register this directory instead of the current one.
        #[arg(long, value_name = "DIR")]
        path: Option<std::path::PathBuf>,

        /// Print the project id and exit without opening a browser.
        #[arg(long)]
        quiet: bool,

        /// Port the ciabatta daemon listens on (default 80, falling back to 8099; or
        /// CIABATTA_DAEMON_PORT).
        #[arg(short = 'p', long)]
        port: Option<u16>,
    },

    /// Print CIABATTA_* variables (resolved from local git) as shell `export`
    /// lines, so you can load them into your shell: eval "$(ciabatta source)"
    Source {
        /// Set/override a variable (KEY=VALUE) in the printed output.
        #[arg(short = 'e', long = "env", value_name = "KEY=VALUE")]
        env: Vec<String>,
    },

    /// Ask the operator for a value from inside a workflow step, and print the
    /// answer to stdout:
    ///
    ///     region=$(ciabatta input "Which region?" --default us-east-1 --env REGION)
    ///
    /// Inside a run, the question goes to whoever is watching it — this
    /// terminal, with a countdown, or a modal in the web app for a `--gui` or
    /// daemon run — and the step waits for the answer. With `--env VAR` and
    /// VAR set, its value is the answer and nobody is asked. A run nobody can
    /// answer (CI, piped output, --tui) takes the `--default`, or fails the
    /// step. How long a question waits is `workspace.input_timeout` in the
    /// root ciabatta.yaml (unlimited unless set), or `--timeout`.
    ///
    /// Outside a run it asks on this terminal, or reads one line from stdin.
    #[command(visible_alias = "read")]
    Input {
        /// The question, one line.
        #[arg(value_name = "PROMPT", default_value = "Enter a value")]
        prompt: String,
        /// Longer text shown with the question — what the value is for,
        /// where to find it. Shown in the web app's dialog and under the
        /// prompt in a terminal.
        #[arg(short = 'd', long, value_name = "TEXT")]
        details: Option<String>,
        /// Use this variable's value when it is set (and not empty), without
        /// asking.
        #[arg(short = 'e', long = "env", value_name = "VAR")]
        env: Option<String>,
        /// The answer when the operator just presses Enter, when the question
        /// times out, or when nobody can be asked.
        #[arg(long, value_name = "VALUE")]
        default: Option<String>,
        /// Mask the answer as it is typed, and in the run's logs.
        #[arg(short = 's', long)]
        secret: bool,
        /// How long to wait for this question, overriding the workspace's
        /// `input_timeout` (`"30s"`, `"5m"`; `0` waits forever).
        #[arg(short = 't', long, value_name = "DURATION")]
        timeout: Option<String>,
        /// Wait for a go-ahead rather than a value: Enter in a terminal, a
        /// Continue button in the web app. Prints nothing. A pause that times
        /// out, or that nobody can see (CI), carries on.
        #[arg(long, conflicts_with = "secret")]
        enter: bool,
        /// Ask a yes-or-no question: Yes and No buttons in the web app,
        /// `[y/n]` in a terminal. Prints `y` or `n` — whatever was typed,
        /// `yes`, `Y` or `true` included — so a script can test
        /// `[ "$answer" = y ]`. `--default` and `--env` take y/n (or
        /// yes/no) too.
        #[arg(long = "yes-no", visible_alias = "confirm", conflicts_with_all = ["secret", "enter"])]
        yes_no: bool,
    },

    /// The Python library for `ciabatta input`, carried in this binary.
    ///
    /// `import ciabatta` gives a Python step `ciabatta.input()`,
    /// `ciabatta.confirm()` (yes/no, returns a bool) and `ciabatta.pause()`,
    /// which ask through the run exactly as `ciabatta input` does — in the
    /// terminal or as a dialog in the web app. Standard library only; Python
    /// 3.9 and newer, on Linux, macOS and Windows. The wheel matches this
    /// binary's version.
    #[command(visible_alias = "py")]
    Python {
        #[command(subcommand)]
        command: PythonCommand,
    },

    /// Run a workflow across the monorepo, by name.
    ///
    /// Equivalent to typing the workflow name directly: `ciabatta workflow
    /// build` and `ciabatta build` do the same thing. Use this longer form when
    /// a workflow's name would collide with one of ciabatta's own commands.
    #[command(visible_alias = "wf")]
    Workflow(WorkflowArgs),

    /// Inspect the environments a workflow can run under.
    Env {
        #[command(subcommand)]
        subcommand: EnvCommand,
    },

    /// Secrets kept by the remote cache, in groups (`dev`, `prod`, …): set them,
    /// list them, and put a group's into this terminal with `use`.
    ///
    /// They live in the remote cache and nowhere else — never in the repo. A
    /// job offloaded from a terminal with a group in use runs with that group's
    /// values too: the executor fetches them for itself.
    #[command(visible_alias = "secret")]
    Secrets {
        #[command(subcommand)]
        subcommand: SecretsCommand,
    },

    /// List what this workspace can do: every sub-workspace, its workflows,
    /// who owns them, and what they need — plus the workflows in the local config.
    ///
    /// This is the answer to "what scripts exist in this monorepo?" without
    /// opening a single package.
    List {
        /// Show only entries matching this term. Searches names, descriptions,
        /// owners, tags, and the commands steps actually run.
        #[arg(short = 's', long, value_name = "TERM")]
        search: Option<String>,

        /// Also list every step inside each workflow.
        #[arg(short = 'v', long)]
        verbose: bool,

        /// Skip the workspace catalogue and list only this project's workflows.
        #[arg(long)]
        workflows: bool,
    },

    /// Create a .ciabatta/ directory with a starter ciabatta.toml in the current directory.
    ///
    /// With --example, generates a complete worked monorepo instead: four
    /// sub-workspaces that really depend on each other, workflows spanning
    /// them, scripts, tags, timeouts, a recovery node, and a README explaining
    /// every part of it. Every step runs, so it works on a bare machine.
    Init {
        /// Opt this directory in as a sub-workspace of a monorepo: writes a
        /// [workspace] identity plus a starter workflow under
        /// .ciabatta/workflows/, instead of a publishing-only config.
        #[arg(long)]
        lib: bool,

        /// Generate a complete example monorepo to learn from — multiple
        /// sub-workspaces, cross-package dependencies, scripts, and a README
        /// that explains the layout. Written to ./ciabatta-example unless
        /// --into says otherwise.
        #[arg(long, conflicts_with = "lib")]
        example: bool,

        /// Where to write the example (--example). Defaults to
        /// ./ciabatta-example.
        #[arg(long, value_name = "DIR", requires = "example")]
        into: Option<std::path::PathBuf>,

        /// Include a Nexus registry and a `release` workflow that publishes to
        /// it as a step on the graph (--example).
        #[arg(long, requires = "example")]
        nexus: bool,

        /// Include a Dockerfile and a `deploy` workflow that builds and pushes
        /// a container image (--example).
        #[arg(long, requires = "example")]
        docker: bool,

        /// Include every optional part of the example (--example).
        #[arg(long, requires = "example")]
        all: bool,

        /// The sub-workspace's name (--lib). Defaults to the directory name.
        #[arg(long, value_name = "NAME")]
        name: Option<String>,

        /// What this sub-workspace is, in one line (--lib). Every package
        /// should have one — it's what `ciabatta list` shows people.
        #[arg(long, value_name = "TEXT")]
        description: Option<String>,

        /// Who owns this sub-workspace (--lib). Defaults to your git user name,
        /// so the scripts you write have someone to ask about them.
        #[arg(long, value_name = "NAME")]
        owner: Option<String>,

        /// Sub-workspaces this one depends on (--lib, repeatable). Accepts
        /// "other" or "other:workflow".
        #[arg(long = "depends-on", value_name = "MEMBER")]
        depends_on: Vec<String>,

        /// Name of the starter workflow to scaffold (--lib). Defaults to build.
        #[arg(long, value_name = "NAME")]
        workflow: Option<String>,

        /// CI/CD system to pre-configure (gitlab, github, jenkins, circleci, azure, bitbucket).
        #[arg(long, value_name = "SYSTEM")]
        ci: Option<String>,

        /// Container runtime to use (docker or podman). When omitted, ciabatta
        /// auto-detects what's installed at run time.
        #[arg(long, value_name = "RUNTIME")]
        containers: Option<String>,

        /// Overwrite an existing .ciabatta/ciabatta.yaml if one exists.
        #[arg(long)]
        force: bool,

        /// Don't tell the daemon about the new workspace.
        ///
        /// `init` registers by default so the checkout shows up in the web app
        /// without you having to run anything else. Registration starts the
        /// daemon if it isn't up, which is rarely what you want inside a
        /// container build or a CI job — pass this there.
        #[arg(long)]
        no_register: bool,

        /// Port the ciabatta daemon listens on (default 80, falling back to 8099; or
        /// CIABATTA_DAEMON_PORT).
        #[arg(short = 'p', long)]
        port: Option<u16>,
    },

    /// Interactive registry browser — inspect registries and walk what has been
    /// published to them.
    #[command(alias = "browse")]
    Tui,

    /// Analyze the codebase dependency graph and serve an interactive view.
    Analyze {
        /// Write the analysis JSON to this path (default: ciabatta-analyze.json).
        #[arg(short = 'o', long)]
        output: Option<std::path::PathBuf>,

        /// Port the ciabatta daemon listens on (default 80, falling back to 8099; or
        /// CIABATTA_DAEMON_PORT).
        #[arg(short = 'p', long)]
        port: Option<u16>,

        /// Only write the JSON; don't open the web view.
        #[arg(long)]
        no_serve: bool,

        /// Query the OSV database for known vulnerabilities (requires network).
        #[arg(long)]
        check_vulns: bool,

        /// Requirements file (adds a "Requirements" column). Overrides config.
        #[arg(long)]
        requirements: Option<std::path::PathBuf>,

        /// Trace CSV (requirement,file) connecting requirements into the graph.
        #[arg(long)]
        trace: Option<std::path::PathBuf>,

        /// Path to ciabatta.toml (overrides .ciabatta/ciabatta.toml discovery).
        #[arg(short = 'c', long)]
        config: Option<std::path::PathBuf>,
    },

    /// Manage a todo list — this project's, or the global one.
    ///
    /// With no arguments, opens the todo page in ciabatta's web app (starting
    /// the background daemon if it isn't already running). Pass a string to add
    /// a task from the command line without opening anything.
    ///
    /// A task added inside a project belongs to that project. `--global` files
    /// it on the global list instead, which is for the things that aren't about
    /// any one repo — that list has its own place on the dashboard.
    Todo {
        /// Task text to add. When given, the task is added and ciabatta exits
        /// (the web app is not opened).
        #[arg(name = "TASK")]
        task: Option<String>,

        /// Add the task to the global list rather than to this project.
        #[arg(short, long)]
        global: bool,

        /// Deprecated and ignored: the daemon already runs in the background,
        /// so the todo app outlives this command either way.
        #[arg(short = 'd', long, hide = true)]
        detach: bool,

        /// Port the ciabatta daemon listens on (default 80, falling back to 8099; or
        /// CIABATTA_DAEMON_PORT).
        #[arg(short = 'p', long)]
        port: Option<u16>,
    },

    /// Speak the Language Server Protocol on stdin/stdout, so an editor can
    /// complete and check `.ciabatta/` files as you type.
    ///
    /// You don't run this yourself — the ciabatta extension for your editor
    /// launches it. See `editors/` in the repository for VS Code and Zed.
    ///
    /// It offers the things only this repository knows: the workflows a
    /// `needs:` can name, the tools the root's `toolchain:` promises to
    /// install, the registries a `push` step can use — and warns when a
    /// reference doesn't resolve. The shape of the files themselves comes from
    /// the JSON Schemas the extensions register.
    Lsp {
        /// Speak over stdin/stdout. Accepted and ignored: it is the only
        /// transport this server has, but LSP clients append the flag to
        /// every server they launch — VS Code's `vscode-languageclient`
        /// among them — and a server that rejects it dies on startup.
        #[arg(long)]
        stdio: bool,
    },

    /// Run a command and stream its logs into a live, searchable web view
    ///
    /// The command runs through your shell, so pipes, &&, and redirects work —
    /// quote the whole thing when you use them:
    ///   ciabatta watch "npm run dev | grep -i error"
    /// Set trigger phrases with -t to get notified when a matching line appears.
    #[command(verbatim_doc_comment)]
    Watch {
        /// The command to run (and its arguments). Everything after `watch` is
        /// captured, including the command's own flags.
        #[arg(
            name = "COMMAND",
            trailing_var_arg = true,
            allow_hyphen_values = true,
            // The other three modes act on sessions that already exist, so they
            // have no command of their own to take.
            required_unless_present_any = ["stop", "attach", "list", "triage"]
        )]
        command: Vec<String>,

        /// Notify when a new log line contains this phrase (repeatable).
        #[arg(short = 't', long = "trigger", value_name = "PHRASE")]
        triggers: Vec<String>,

        /// Cap the in-memory log buffer; older lines are dropped past this.
        #[arg(long, default_value_t = 200_000)]
        max_lines: usize,

        /// Port the ciabatta daemon listens on (default 80, falling back to 8099; or
        /// CIABATTA_DAEMON_PORT).
        #[arg(short = 'p', long)]
        port: Option<u16>,

        /// Don't open the browser automatically.
        #[arg(long)]
        no_open: bool,

        /// Stop a running watch session by id and exit. Sessions are listed on
        /// the Watch page; Ctrl-C only detaches from one.
        #[arg(long, value_name = "ID", conflicts_with = "COMMAND")]
        stop: Option<u64>,

        /// Tail an existing session by id instead of starting a command.
        ///
        /// The daemon owns a session, so it outlives the terminal that started
        /// it. `ciabatta watch --list` shows what's running.
        #[arg(
            long,
            visible_alias = "session",
            value_name = "ID",
            conflicts_with_all = ["COMMAND", "stop"]
        )]
        attach: Option<u64>,

        /// List the sessions the daemon is running and exit.
        #[arg(long, conflicts_with_all = ["COMMAND", "stop", "attach"])]
        list: bool,

        /// Open triage in the browser: compare two sessions' logs to find the
        /// lines only one of them printed. Name the two sessions, or leave
        /// them out to pick in the page (it starts on the newest two).
        ///   ciabatta watch --triage
        ///   ciabatta watch --triage 3 4
        #[arg(
            long,
            value_name = "ID",
            num_args = 0..=2,
            conflicts_with_all = ["COMMAND", "stop", "attach", "list"]
        )]
        triage: Option<Vec<u64>>,

        /// Elect this env profile first, exactly as a run's `--env-profile`
        /// does: each workspace's `.ciabatta/.env.NAME` is copied into its
        /// `.env`, and the command sees those values. Without it, the watch
        /// uses whichever profile is active already.
        #[arg(long = "env-profile", alias = "env_profile", value_name = "NAME")]
        env_profile: Option<String>,
    },

    /// AI assistant: chat with an LLM that learns your codebase architecture.
    ///
    /// With no subcommand, opens a chat TUI and serves the live architecture
    /// mind map in the browser. The assistant tags files as it works (you
    /// confirm the tags), and your feedback trains a per-project confidence
    /// score stored under .ciabatta/ai/.
    Ai {
        #[command(subcommand)]
        subcommand: Option<AiCommand>,

        /// Port for the live mind-map / daemon web view.
        #[arg(short = 'p', long, default_value_t = 8095, global = true)]
        port: u16,

        /// Don't start the mind-map web server alongside the TUI.
        #[arg(long)]
        no_graph: bool,

        /// Assistant mode: plan (research only, no edits), edit (changes wait
        /// for your approval), or auto (changes apply immediately).
        /// Shift-Tab cycles modes inside the TUI.
        #[arg(long, default_value = "edit", global = true)]
        mode: String,

        /// Resume the most recent saved conversation instead of starting a new
        /// one. Conversations are stored under .ciabatta/ai/conversations/.
        #[arg(short = 'c', long = "continue", global = true)]
        continue_last: bool,
    },

    /// Manage the background daemon that serves ciabatta's web apps.
    ///
    /// You rarely need this: any command with a web view starts the daemon
    /// automatically. These subcommands are for when you want to inspect it,
    /// restart it, or read its log.
    Daemon {
        #[command(subcommand)]
        subcommand: DaemonCommand,
    },

    /// Configuration helpers.
    Config {
        #[command(subcommand)]
        subcommand: ConfigCommand,
    },

    /// Interactively set up your project: add registries, or auto-suggest workflows.
    Configure {
        #[command(subcommand)]
        subcommand: Option<ConfigureCommand>,
    },

    /// Explain one target: where it lives, and everything it depends on
    ///
    /// The two questions a monorepo makes hard to answer, together — *where was
    /// this written down?* and *why did it rebuild?* Prints the file the target
    /// is declared in, the directory it runs in, the chain of targets that
    /// reaches it, its input and output files, the variables it keys on, the
    /// commands it runs, and what the cache would do with all of it.
    ///
    ///   ciabatta why api:build       one step of a workflow
    ///   ciabatta why build           every step of the workflow called build
    ///   ciabatta why api:build --all  ...naming every input file
    ///   ciabatta why api:build --json
    #[command(verbatim_doc_comment)]
    Why {
        /// The target: a graph node (`api:build`), a bare step name, or a whole
        /// workflow or workflow.
        #[arg(name = "TARGET")]
        target: String,

        /// List every input and output file by name, instead of counting them.
        ///
        /// The files are printed in the order they're hashed into the cache
        /// key, so this is how you find the one that shouldn't be there — a
        /// generated file nobody excluded, a stray backup, a vendored tree —
        /// when the count looks wrong.
        #[arg(long, short)]
        all: bool,

        /// Print the answer as JSON, for scripting.
        #[arg(long)]
        json: bool,

        /// Set an environment variable (KEY=VALUE), as a run would.
        #[arg(short = 'e', long = "env", value_name = "KEY=VALUE")]
        env: Vec<String>,

        /// Derive CIABATTA_* variables from local git.
        #[arg(long)]
        local: bool,
    },

    /// Show what a run would reuse from the cache and what it would rebuild
    ///
    /// Runs nothing. For every step it prints the decision — up to date, a
    /// cache hit, or a rebuild — and for a rebuild, exactly what changed:
    /// which input files (with the lines), which environment variables, and
    /// which upstream stages produced something different.
    ///
    ///   ciabatta dry-run build           what would this build actually do?
    ///   ciabatta dry-run build --diff    …and show me the lines
    #[command(verbatim_doc_comment, name = "dry-run", visible_alias = "dryrun")]
    DryRun {
        /// Workflows and/or workflows to plan. With none, plans every
        /// run-capable workflow in this project.
        #[arg(name = "TARGET")]
        targets: Vec<String>,

        /// Show the line-by-line diff for every changed input file, not just
        /// which files moved.
        #[arg(long, short)]
        diff: bool,

        /// Print the plan as JSON, for scripting.
        #[arg(long)]
        json: bool,

        /// Set an environment variable (KEY=VALUE). Cached builds key on the
        /// variables their config declares, so this can change the answer.
        #[arg(short = 'e', long = "env", value_name = "KEY=VALUE")]
        env: Vec<String>,

        /// Derive CIABATTA_* variables from local git.
        #[arg(long)]
        local: bool,

        /// Path to the ciabatta config (overrides discovery).
        #[arg(short = 'c', long)]
        config: Option<std::path::PathBuf>,
    },

    /// Set up and inspect this workspace's build cache.
    ///
    /// Caching is off until a workspace opts in, because a cache that turns
    /// itself on is a cache that will one day serve a stale artifact nobody
    /// asked it to keep. `ciabatta cache init` is the way in: it looks at what
    /// is actually in the directory and proposes the inputs and outputs.
    Cache {
        #[command(subcommand)]
        subcommand: CacheCommand,
    },

    /// Executors: machines that run offloaded workflows, managed by the project's remote cache
    ///
    ///   ciabatta executor start                    run this machine as one: advertise, pair, take jobs
    ///   ciabatta executor list                     the executors paired with the cache, online now
    ///   ciabatta executor status <NAME>            what one is doing, and when it was online
    ///   ciabatta executor stop <NAME>              cancel the job it's running
    ///   ciabatta executor remove <NAME>            unpair it from the cache
    #[command(verbatim_doc_comment)]
    Executor {
        #[command(subcommand)]
        subcommand: ExecutorCommand,
    },

    /// Look after jobs started with --offload
    ///
    ///   ciabatta offload list                      recent jobs for this project
    ///   ciabatta offload logs <N>                  follow a job's log
    ///   ciabatta offload fetch <N>                 download a finished job's outputs
    ///   ciabatta offload cancel <N>                stop a job
    #[command(verbatim_doc_comment)]
    Offload {
        #[command(subcommand)]
        subcommand: OffloadCommand,
    },

    /// Run or connect to a shared remote cache
    ///
    ///   ciabatta remote-cache init                 write a server config
    ///   ciabatta remote-cache start                run the server
    ///   ciabatta remote-cache login <URL>          connect this machine to one
    #[command(verbatim_doc_comment, name = "remote-cache", visible_alias = "rc")]
    RemoteCache {
        #[command(subcommand)]
        subcommand: RemoteCacheCommand,
    },

    /// Manage this ciabatta installation.
    #[command(name = "self")]
    Zelf {
        #[command(subcommand)]
        subcommand: SelfCommand,
    },

    /// Turn an existing script into a ciabatta workflow
    ///
    /// A workflow *is* a script — this reads one, works out what it needs and
    /// what it produces, and writes the workflow into this workspace's
    /// `.ciabatta/` so it can join the graph like everything else.
    ///
    ///   ciabatta convert --script scripts/build.sh
    #[command(verbatim_doc_comment)]
    Convert {
        /// The script to convert.
        #[arg(long, short, value_name = "PATH")]
        script: std::path::PathBuf,

        /// Name for the generated workflow. Defaults to the script's filename.
        #[arg(long, short, value_name = "NAME")]
        name: Option<String>,

        /// Print the generated workflow instead of writing it.
        #[arg(long)]
        dry_run: bool,

        /// Overwrite an existing workflow of the same name.
        #[arg(long)]
        force: bool,
    },

    /// Any other name is a workflow: `ciabatta build`, `ciabatta test`, …
    ///
    /// Captured raw and re-parsed as [`WorkflowArgs`], which is why the flags
    /// after the name behave exactly as they do under `ciabatta workflow`.
    /// Versioned releases: named, never-evicted snapshots of build outputs,
    /// published by a `kind: release-push` step and fetched back by a
    /// `kind: release-pull` one — or by hand, with these commands.
    Releases {
        #[command(subcommand)]
        command: ReleasesCommand,
    },

    #[command(external_subcommand)]
    External(Vec<String>),
}

#[derive(Subcommand, Debug)]
pub enum CacheCommand {
    /// Work out what a workflow reads and writes, and write a `cache:` section
    /// into its file proposing it.
    ///
    /// The proposal comes from the directory's real contents rather than from a
    /// template, because the one thing that has to be right is `inputs` — a
    /// build that reads a file nobody declared will be served a stale artifact.
    ///
    /// What a build reads is a property of that build, so the section lands in
    /// `.ciabatta/workflows/<name>.yaml` next to the steps it describes: a
    /// `build` and a `test` in the same package read different files and should
    /// be able to say so.
    Init {
        /// Which workflow to describe. With one workflow here it's optional;
        /// with several, name the one you mean. Leave it off with `--remote`
        /// to configure only the remote cache.
        #[arg(name = "WORKFLOW")]
        workflow: Option<String>,

        /// Turn caching on straight away. Without this the section is written
        /// with `enabled: false` for you to review first.
        #[arg(long)]
        enable: bool,

        /// Point the whole project at a remote cache. This goes in the root
        /// `ciabatta.yaml` — it's one server for every workflow and every
        /// sub-workspace, so no workflow needs naming for it.
        #[arg(long, value_name = "URL")]
        remote: Option<String>,

        /// Overwrite an existing `cache:` section.
        #[arg(long)]
        force: bool,
    },

    /// What the local cache is holding, and what it has saved.
    Status,

    /// Delete every cached entry for this project.
    Clean {
        /// Skip the confirmation prompt.
        #[arg(long, short)]
        yes: bool,

        /// Clear the pull cache instead (~/.ciabatta/cache/pulls/): the last
        /// copy of everything a registry pull fetched, shared by every project
        /// on this machine. This project's build entries are left alone.
        #[arg(long)]
        pulls: bool,
    },

    /// Apply a retention policy to the local cache.
    Prune {
        /// Evict entries unused for longer than this (`30d`, `12h`).
        #[arg(long, value_name = "DURATION")]
        max_age: Option<String>,

        /// Cap the store at this size (`10GB`, `500MB`).
        #[arg(long, value_name = "SIZE")]
        max_size: Option<String>,

        /// Cap the number of entries.
        #[arg(long, value_name = "N")]
        max_entries: Option<usize>,

        /// Show what would be evicted without removing anything.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum SecretsCommand {
    /// List the groups and the secrets in each — names only. Values are never
    /// listed.
    List {
        /// Only this group.
        group: Option<String>,
    },
    /// Set a secret in a group, making the group if it's new. The value is
    /// read from stdin when it's piped, and asked for (not echoed) otherwise —
    /// pass it as an argument only when shell history doesn't matter.
    Set {
        /// The group, e.g. `dev` or `prod`.
        group: String,
        /// The secret's name: the variable it becomes, e.g. `TF_VAR_root_password`.
        name: String,
        /// The value. Omit it to be asked, or to pipe it in.
        value: Option<String>,
    },
    /// Remove a secret from a group. The group goes with its last secret.
    #[command(visible_alias = "remove")]
    Rm { group: String, name: String },
    /// Put a group's secrets into this terminal's environment.
    ///
    /// A program can't change the shell that started it, so this prints the
    /// group as `export` lines for the shell to run:
    ///
    ///     eval "$(ciabatta secrets use dev)"
    ///
    /// In GitHub Actions it writes them to `$GITHUB_ENV` instead (masked in
    /// the log), so every later step has them. Either way `CIABATTA_SECRETS`
    /// is set to the group, which is how an offloaded job knows to fetch it.
    Use {
        group: String,
        /// The syntax to print: `sh` (bash, zsh, …), `fish`, `powershell`, or
        /// `github` for `$GITHUB_ENV`. Defaults to `github` inside GitHub
        /// Actions and `sh` elsewhere.
        #[arg(long, value_name = "SHELL")]
        shell: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum EnvCommand {
    /// List the env profiles this workspace has — every `.ciabatta/.env.<name>`
    /// file, grouped by name — and which one each `.env` was copied from.
    List,
    /// Elect a profile: copy each workspace's `.ciabatta/.env.<name>` into its
    /// `.env`. A `.env` that isn't an unedited copy of a profile is backed up
    /// to `.env.bak` (or the next free `.env.bak.N`) first.
    Use {
        /// The profile to elect, e.g. `dev` for `.ciabatta/.env.dev`.
        name: String,
        /// Say what would be copied and backed up, and change nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Show every variable a run would resolve, as if it were about to start —
    /// its value, where it came from, and which steps read it — and run
    /// nothing.
    ///
    /// Takes the flags a run takes that change its environment, so
    /// `ciabatta env show build -e PROFILE=release --env-profile staging`
    /// answers "what would `ciabatta build` see if I typed that?". Arguments
    /// after `...` count too. With no workflow, it shows what the `.env`
    /// search from here resolves on its own. Secret-looking values are masked.
    Show(EnvShowArgs),
}

/// What `ciabatta env show` takes: the parts of a run that decide its
/// environment, and none of the parts that decide how it is shown or run.
#[derive(Args, Debug, Clone, Default)]
pub struct EnvShowArgs {
    /// The workflow whose run to show (`build`, `test`, …). Omit it for the
    /// `.env` search on its own.
    #[arg(name = "WORKFLOW")]
    pub workflow: Option<String>,

    /// Further workflows folded into the same run, as `ciabatta build test`.
    #[arg(name = "ALSO")]
    pub also: Vec<String>,

    /// Start only from these sub-workspaces (repeatable), as a run's `--only`.
    #[arg(long, value_name = "MEMBER")]
    pub only: Vec<String>,

    /// The whole monorepo's graph even from inside a sub-workspace.
    #[arg(long, conflicts_with = "only")]
    pub all: bool,

    /// Only the steps matching this term (repeatable), as a run's `--filter`.
    #[arg(short = 'f', long = "filter", value_name = "TERM")]
    pub filter: Vec<String>,

    /// Don't follow dependencies into other sub-workspaces.
    #[arg(long, alias = "isolated")]
    pub solo: bool,

    /// Set an environment variable (KEY=VALUE), as a run would.
    #[arg(short = 'e', long = "env", value_name = "KEY=VALUE")]
    pub env: Vec<String>,

    /// The release the run would work with (`-e CIABATTA_RELEASE=<VERSION>`).
    #[arg(long, value_name = "VERSION")]
    pub release: Option<String>,

    /// Resolve as a run with this env profile would. Nothing is copied: the
    /// profile's values are read where they are.
    #[arg(long = "env-profile", alias = "env_profile", value_name = "NAME")]
    pub env_profile: Option<String>,

    /// Derive CIABATTA_BRANCH/_COMMIT/_TAG/_BUILD_NUMBER from local git.
    #[arg(long)]
    pub local: bool,

    /// Print the report as JSON instead.
    #[arg(long)]
    pub json: bool,
}

#[derive(Subcommand, Debug)]
pub enum RemoteCacheCommand {
    /// Write a config for a new remote cache server.
    Init {
        /// Where to write it. Defaults to the current directory.
        #[arg(long, value_name = "DIR")]
        into: Option<std::path::PathBuf>,

        /// Port the server should listen on.
        #[arg(short, long)]
        port: Option<u16>,

        /// Directory for the artifact store, relative to the config.
        #[arg(long, value_name = "DIR", default_value = "storage")]
        storage: String,

        /// Serve HTTPS: generate a self-signed certificate under `tls/` and
        /// point the config at it. Swap in a certificate from your own CA by
        /// editing `server.tls`.
        #[arg(long)]
        tls: bool,

        /// A hostname or IP clients will use to reach the server, added to the
        /// generated certificate. Repeatable. `localhost` and this machine's
        /// hostname are always included.
        #[arg(long = "tls-host", value_name = "HOST", requires = "tls")]
        tls_hosts: Vec<String>,

        /// Overwrite an existing config.
        #[arg(long)]
        force: bool,
    },

    /// Run the remote cache server in the foreground.
    Start {
        /// Path to the server config. Defaults to `remote-cache.yaml` in the
        /// current directory.
        #[arg(short, long, value_name = "FILE")]
        config: Option<std::path::PathBuf>,

        /// Override the configured port.
        #[arg(short, long)]
        port: Option<u16>,
    },

    /// Log this machine in to a remote cache.
    Login {
        /// The server's base URL, e.g. http://cache.example.com:8380.
        #[arg(name = "URL")]
        url: String,

        /// Don't verify the server's TLS certificate.
        ///
        /// For a cache behind a self-signed certificate, or an internal CA this
        /// machine doesn't have. Remembered for later commands against the same
        /// server. With it off, HTTPS is an encrypted channel to whoever
        /// answered — so the artifacts you're handed are only as trustworthy as
        /// the network.
        #[arg(long)]
        no_tls_verify: bool,

        /// Trust this PEM certificate for the server — the one `remote-cache
        /// init --tls` generated, or your internal CA's. Remembered for later
        /// commands, and a safer answer to a self-signed certificate than
        /// `--no-tls-verify`. On a machine that never logs in (a CI runner),
        /// set `CIABATTA_REMOTE_CA` instead.
        #[arg(long, value_name = "FILE", conflicts_with = "no_tls_verify")]
        ca_cert: Option<std::path::PathBuf>,

        /// Username. Prompted for when the server needs one and it's omitted.
        #[arg(short, long)]
        username: Option<String>,

        /// Read the password (or token) from this environment variable instead
        /// of prompting — how CI logs in without a terminal.
        #[arg(long, value_name = "VAR")]
        password_env: Option<String>,
    },

    /// Forget the saved session for a remote cache.
    Logout {
        /// The server to log out of. With none, logs out of all of them.
        #[arg(name = "URL")]
        url: Option<String>,
    },

    /// Show a remote cache's stats: hits, misses, storage, and retention.
    Status {
        /// The server to ask. Defaults to the one this workspace is configured
        /// to use.
        #[arg(name = "URL")]
        url: Option<String>,
    },

    /// Upload a new ciabatta binary to a remote cache
    ///
    /// The cache hands it out from then on: clients on that platform are told
    /// a newer ciabatta is available, and `ciabatta self update` installs it.
    /// With --apply the cache also runs it — it swaps its own binary (keeping
    /// the old one as `<name>.previous`) and restarts in place.
    ///
    /// Needs an admin login and the cache's `update` password; a cache whose
    /// config sets no `update` password refuses uploads altogether.
    ///
    ///   ciabatta remote-cache upload ./ciabatta --apply
    ///   ciabatta remote-cache upload ciabatta.exe --platform windows --version 0.7.1
    #[command(verbatim_doc_comment)]
    Upload {
        /// The binary — the executable itself, not the release archive.
        #[arg(name = "BINARY")]
        binary: std::path::PathBuf,

        /// The cache to upload to. Defaults to the one this workspace uses.
        #[arg(long, value_name = "URL")]
        url: Option<String>,

        /// Which platform it is for: linux, macos or windows. Defaults to
        /// this machine's.
        #[arg(long, value_name = "PLATFORM")]
        platform: Option<String>,

        /// The version it is. Needed only for a platform the cache can't run
        /// — it asks a binary for its own platform itself.
        #[arg(long, value_name = "VERSION")]
        version: Option<String>,

        /// Have the cache run it too: replace its own binary and restart.
        #[arg(long)]
        apply: bool,

        /// Read the `update` password from this environment variable instead
        /// of prompting.
        #[arg(long, value_name = "VAR")]
        password_env: Option<String>,
    },

    /// Mint a token for a user and print the config line to add.
    #[command(name = "add-user")]
    AddUser {
        /// The username.
        #[arg(name = "NAME")]
        name: String,

        /// Give them read access but not write access.
        #[arg(long)]
        read_only: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum SelfCommand {
    /// Update this ciabatta binary from the remote cache that serves it.
    ///
    /// The cache your workspace is already configured against advertises a
    /// build and its SHA-256; this downloads it, checks the hash, and swaps the
    /// binary over only if it matches.
    Update {
        /// The cache to update from. Defaults to the one this workspace uses.
        #[arg(long, value_name = "URL")]
        from: Option<String>,

        /// Check whether an update is available and exit.
        #[arg(long)]
        check: bool,

        /// Install even when the advertised build is what's already running.
        #[arg(long)]
        force: bool,
    },

    /// Check every workflow in the workspace for what would stop it running
    ///
    /// Compiles each sub-workspace's every workflow the way a run would, and
    /// lists each one that's broken: a config file that doesn't parse, a
    /// `needs` or `depends_on` naming a sub-workspace, workflow or step that
    /// doesn't exist, an `on_error` route to nowhere, a dependency cycle, a
    /// push to a registry nobody defines. Exits non-zero when it finds any, so
    /// it can gate CI.
    ///
    ///   ciabatta self lint
    ///   ciabatta self lint --json
    #[command(verbatim_doc_comment)]
    Lint {
        /// Print the report as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Stop everything ciabatta has running on this machine and free every run slot
    ///
    /// For when a run waits for a slot that nothing should be holding. Stops
    /// the daemon — and the runs and watch sessions it keeps — kills every run
    /// that still holds a slot along with what it started, and clears
    /// `~/.ciabatta/run-slots`. The daemon starts again the next time it's
    /// needed.
    ///
    ///   ciabatta self reset
    #[command(verbatim_doc_comment)]
    Reset,

    /// Draw every workflow and step in the workspace as one graph, to find the dangling ones
    ///
    /// Prints which workflows nothing connects to — nothing needs them, they
    /// need nothing, and no other sub-workspace shares their name — and which
    /// steps their workflow leaves unordered, then opens the web app on the
    /// whole-workspace graph. There, as on a run's graph, clicking a node lets
    /// you connect it: add what it needs, or make another workflow wait for
    /// it, and save the change to the workflow files.
    ///
    ///   ciabatta self graph
    ///   ciabatta self graph --no-open
    ///   ciabatta self graph --json
    #[command(verbatim_doc_comment)]
    Graph {
        /// Print the dangling report as JSON and don't open the web app.
        #[arg(long)]
        json: bool,

        /// Print the report and the page's URL, but don't open a browser.
        #[arg(long)]
        no_open: bool,

        /// The daemon's port, when it isn't the default.
        #[arg(long, value_name = "PORT")]
        port: Option<u16>,
    },
}

/// Parses a bare `ciabatta <workflow> [flags]` invocation.
///
/// An external subcommand arrives as raw argv, which this re-parses through the
/// exact [`WorkflowArgs`] definition `ciabatta workflow` uses — so the two
/// spellings can't drift apart.
#[derive(Parser, Debug)]
#[command(
    name = "ciabatta",
    about = "Run a workflow across every sub-workspace that defines one"
)]
pub struct WorkflowInvocation {
    #[command(flatten)]
    pub args: WorkflowArgs,
}

/// Arguments for running a workflow across the monorepo.
///
/// Ciabatta collects every sub-workspace's workflow of this name, follows the
/// dependencies each one declares, and runs the resulting graph in order.
#[derive(Args, Debug, Clone)]
pub struct WorkflowArgs {
    /// The workflow to run (`build`, `test`, `lint`, …). Omit it to see what
    /// workflows this workspace defines.
    #[arg(name = "WORKFLOW")]
    pub workflow: Option<String>,

    /// Further workflows to fold into the same graph, so `ciabatta build test`
    /// compiles both at once rather than running one and then the other.
    #[arg(name = "ALSO")]
    pub also: Vec<String>,

    /// Start only from these sub-workspaces (repeatable). Their dependencies
    /// still come along unless --solo is given.
    #[arg(long, value_name = "MEMBER")]
    pub only: Vec<String>,

    /// Run the whole monorepo's graph even from inside a sub-workspace.
    ///
    /// Without it, running a workflow from inside a package that defines it is
    /// the same as `--only <that package>`: that package and what it needs.
    #[arg(long, conflicts_with = "only")]
    pub all: bool,

    /// Run only the steps matching this term (repeatable). Accepts
    /// tag:<name>, workspace:<name>, kind:<name>, owner:<name>, step:<name>,
    /// or a bare word; prefix with ! to exclude.
    #[arg(short = 'f', long = "filter", value_name = "TERM")]
    pub filter: Vec<String>,

    /// Don't follow dependencies into other sub-workspaces — run just what was
    /// selected, for when everything upstream is already built.
    #[arg(long, alias = "isolated")]
    pub solo: bool,

    /// Print the graph and exit without running anything.
    #[arg(long)]
    pub graph: bool,

    /// Set an environment variable (KEY=VALUE) for every step.
    #[arg(short = 'e', long = "env", value_name = "KEY=VALUE")]
    pub env: Vec<String>,

    /// The release this run works with: what a `kind: release-pull` step
    /// fetches and a `kind: release-push` step publishes, unless the step
    /// names a `release.version` of its own. Shorthand for
    /// `-e CIABATTA_RELEASE=<VERSION>`.
    #[arg(long, value_name = "VERSION")]
    pub release: Option<String>,

    /// Show the graph and everything it would do, without executing a step.
    #[arg(long)]
    pub dry_run: bool,

    /// Ignore the cache and run every step, even ones whose outputs are up to
    /// date. What each step produces is still stored, so this is also how to
    /// refresh entries you don't trust.
    #[arg(long)]
    pub force: bool,

    /// Run only the graph's registry pulls (Nexus, Artifactory, S3, generic
    /// endpoints): download what they fetch into this machine's pull cache and
    /// run nothing else — no build steps, no pushes, working tree untouched. A
    /// pull that later can't reach its registry (off the VPN, on a plane) is
    /// served from that copy, with a warning that it's using only the cache.
    #[arg(
        long = "fetch-only",
        conflicts_with_all = ["dry_run", "graph", "from_failed", "prefetch"]
    )]
    pub fetch_only: bool,

    /// Put a `prefetch` node at the front of the graph that downloads
    /// everything its registry pulls fetch, before any other step starts. The
    /// pull steps then copy from what it fetched. `workspace.prefetch: true`
    /// in the root config makes this the default.
    #[arg(long, conflicts_with = "no_prefetch")]
    pub prefetch: bool,

    /// Don't add the `prefetch` node, even though `workspace.prefetch: true`
    /// asks for it.
    #[arg(long = "no-prefetch")]
    pub no_prefetch: bool,

    /// Carry on from where the last run of this workflow failed: the steps that
    /// passed are not run again, and the failed step and everything behind it
    /// are. The graph is compiled fresh, so a step whose command has changed
    /// runs again, and so does whatever follows it.
    #[arg(long, conflicts_with = "force")]
    pub from_failed: bool,

    /// Start now, even when this workspace already has as many runs going on
    /// this machine as `workspace.max_concurrent_runs` allows. The run takes
    /// no slot, so it doesn't hold anyone else up either.
    #[arg(long)]
    pub start_anyway: bool,

    /// Keep the run going and restart what changes: every step that declares
    /// `cache.inputs` has those files watched, and when one changes that step
    /// is restarted — cut short if it's running — along with everything
    /// downstream of it. A background task is restarted in place. Once the
    /// graph has settled the run stays up, watching, until it's stopped.
    #[arg(
        long,
        conflicts_with_all = ["dry_run", "fetch_only", "offload", "authoritative", "graph"]
    )]
    pub respawn: bool,

    /// Run on an executor instead of here, through the project's remote
    /// cache. The executor clones the repository at this commit — so it has
    /// to be committed and pushed — runs the workflow, and streams its log
    /// back. Files the steps declare as cache `outputs` come back into
    /// `offloaded/<execution number>/` (or `workspace.offload_dir`). Ctrl-C
    /// stops watching, not the job; `ciabatta offload cancel <N>` stops it.
    #[arg(long)]
    pub offload: bool,

    /// Offload to the executor of this name, rather than the first free one.
    /// Implies --offload. `ciabatta executor list` lists them.
    #[arg(long = "offload-to", value_name = "EXECUTOR")]
    pub offload_to: Option<String>,

    /// Offload to an executor tagged with this, as tagged on the cache's
    /// Executors page. Repeatable, or comma-separated: the executor needs
    /// every one. Implies --offload; with --offload-to, that executor must
    /// have them.
    #[arg(
        long = "offload-tag",
        value_name = "TAG",
        value_delimiter = ',',
        action = clap::ArgAction::Append
    )]
    pub offload_tags: Vec<String>,

    /// How many steps may run at once. Steps whose dependencies are met run
    /// side by side; `-j 1` runs them one at a time, as ciabatta used to.
    /// Defaults to `CIABATTA_JOBS`, then to the number of CPUs — against which
    /// idle steps, like a dev server that is up, don't count.
    #[arg(short = 'j', long, value_name = "N")]
    pub jobs: Option<usize>,

    /// Run with an env profile: each workspace's `.ciabatta/.env.<NAME>` is
    /// copied into its `.env` first (as `ciabatta env use <NAME>` does), backing
    /// up a `.env` that isn't an unedited profile copy to `.env.bak`.
    /// `ciabatta env list` shows the profiles this workspace has.
    #[arg(long = "env-profile", alias = "env_profile", value_name = "NAME")]
    pub env_profile: Option<String>,

    /// Once the run is over, say where the time went: compiling the graph,
    /// deciding what to reuse, waiting on steps, storing what they produced —
    /// and what the cache was doing meanwhile. For a run that is slower than
    /// its steps are.
    #[arg(long, conflicts_with_all = ["graph", "gui", "offload", "offload_to", "offload_tags", "fetch_only"])]
    pub diagnostics: bool,

    /// Hold every step to the files it declared: run it in an isolated copy of
    /// the tree containing only its `cache.inputs`, then take its declared
    /// outputs back.
    ///
    /// This is how you find out that an `inputs:` list is incomplete. A step
    /// that reads a file it never declared can't find it here and fails, with
    /// its sandbox left on disk to look at — instead of quietly being handed a
    /// stale cached result weeks later, when the undeclared file has changed
    /// and nothing noticed.
    ///
    /// Opt-in, and slower: every declared input is copied before the step
    /// runs. Steps that declare no inputs aren't isolated at all and are
    /// reported at the end, since an empty directory would fail them for
    /// reasons unrelated to what they declared.
    #[arg(long)]
    pub authoritative: bool,

    /// Also stage this path into every --authoritative sandbox (repeatable),
    /// as a symlink, relative to the project root.
    ///
    /// For the ambient state a step needs but that isn't a source file:
    /// `node_modules`, a shared `target/`, a lockfile a package manager
    /// insists on finding. Listing those under `cache.inputs` would put a
    /// hundred thousand derived files in the cache key and call them sources.
    ///
    /// Everything named here is outside what --authoritative vouches for. That
    /// it has to be retyped rather than saved in a config file is the point:
    /// a weakened check should stay visible.
    #[arg(long = "sandbox-also", value_name = "GLOB", requires = "authoritative")]
    pub sandbox_also: Vec<String>,

    /// How to show the run: `terminal` (plain progress), `tui` (a live view
    /// of every step and its output) or `gui` (the web app). Defaults to
    /// `CIABATTA_VIZ`, then to `terminal`.
    #[arg(long, value_enum, value_name = "MODE", conflicts_with_all = ["tui", "gui", "no_tui"])]
    pub viz: Option<Viz>,

    /// Run inside the live TUI instead of printing plain progress. Shorthand
    /// for `--viz tui`.
    #[arg(long)]
    pub tui: bool,

    /// Print plain progress, even when `CIABATTA_VIZ` asks for the TUI or the
    /// web app. Shorthand for `--viz terminal`.
    #[arg(long)]
    pub no_tui: bool,

    /// Watch the run live in a browser instead of the terminal. Shorthand for
    /// `--viz gui`.
    #[arg(long)]
    pub gui: bool,

    /// Derive CIABATTA_BRANCH/_COMMIT/_TAG/_BUILD_NUMBER from local git.
    #[arg(long)]
    pub local: bool,

    /// Port the ciabatta daemon listens on (with --gui).
    #[arg(short = 'p', long)]
    pub port: Option<u16>,
}

/// Where a run is shown. Picked per run by `--viz`/`--tui`/`--gui`/`--no-tui`,
/// or for every run by [`VIZ_VAR`].
#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Viz {
    /// Plain progress, line by line — what CI and pipes get.
    Terminal,
    /// The live TUI: every step down the left, its output on the right.
    Tui,
    /// The web app, through the daemon.
    Gui,
}

/// The environment variable that sets how every run is shown by default.
pub const VIZ_VAR: &str = "CIABATTA_VIZ";

impl Viz {
    /// Read a [`VIZ_VAR`] value. Blank means unset; anything else unknown is an
    /// error rather than a silent fallback, so a typo doesn't look like the
    /// setting being ignored.
    pub fn from_env_value(raw: &str) -> anyhow::Result<Option<Viz>> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" => Ok(None),
            "terminal" | "plain" => Ok(Some(Viz::Terminal)),
            "tui" => Ok(Some(Viz::Tui)),
            "gui" | "web" => Ok(Some(Viz::Gui)),
            other => anyhow::bail!(
                "{VIZ_VAR}={other} isn't a way to show a run: use terminal, tui or gui."
            ),
        }
    }
}

impl WorkflowArgs {
    /// How this invocation shows its run.
    ///
    /// A flag typed for this run wins. Otherwise [`VIZ_VAR`] decides — but only
    /// when someone is at the terminal: piped, in CI, or nested inside another
    /// run's step, a TUI has no screen to draw on and a browser tab has nobody
    /// to look at it, so the run prints plain progress instead.
    pub fn viz(&self) -> anyhow::Result<Viz> {
        use std::io::IsTerminal;
        let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
        self.viz_from(std::env::var(VIZ_VAR).ok().as_deref(), interactive)
    }

    fn viz_from(&self, env: Option<&str>, interactive: bool) -> anyhow::Result<Viz> {
        if let Some(viz) = self.viz {
            return Ok(viz);
        }
        // `--gui` beside `--no-tui` has always meant the browser: `--no-tui`
        // only ever spoke for the terminal.
        if self.gui {
            return Ok(Viz::Gui);
        }
        if self.no_tui {
            return Ok(Viz::Terminal);
        }
        if self.tui {
            return Ok(Viz::Tui);
        }
        match env.map(Viz::from_env_value).transpose()?.flatten() {
            Some(viz) if interactive => Ok(viz),
            _ => Ok(Viz::Terminal),
        }
    }
}

#[derive(Subcommand, Debug)]
pub enum ReleasesCommand {
    /// List the releases this project has published, locally and on its
    /// remote cache.
    List {
        /// Only releases with this name.
        #[arg(long)]
        name: Option<String>,
    },
    /// Fetch a release's files into a directory.
    Pull {
        /// The version to fetch. Defaults to $CIABATTA_RELEASE.
        version: Option<String>,
        /// Which release, when a project publishes several. Defaults to the
        /// project's name.
        #[arg(long)]
        name: Option<String>,
        /// Where to write the files. Defaults to the current directory.
        #[arg(long, value_name = "DIR")]
        into: Option<std::path::PathBuf>,
    },
    /// Publish files as a release, the way a `kind: release-push` step does.
    Push {
        /// The version to publish. Defaults to $CIABATTA_RELEASE, then to the
        /// git tag on HEAD.
        version: Option<String>,
        /// Globs for the files to publish, relative to the current directory.
        #[arg(long = "file", short = 'f', value_name = "GLOB", required = true)]
        files: Vec<String>,
        /// Which release, when a project publishes several. Defaults to the
        /// project's name.
        #[arg(long)]
        name: Option<String>,
        /// Replace an existing release of this version with different files.
        #[arg(long)]
        overwrite: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum AiCommand {
    /// Interactively configure the assistant (Claude or an OpenAI-compatible
    /// endpoint) and write the [ai] section into .ciabatta/ciabatta.toml.
    Setup,

    /// Ask a one-shot question and print the answer (no TUI).
    Ask {
        /// The question. Everything after `ask` is captured.
        #[arg(name = "PROMPT", trailing_var_arg = true, required = true)]
        prompt: Vec<String>,
    },

    /// Run only the AI assistant daemon: the live mind map plus a JSON API
    /// (POST /api/ask, /api/feedback, /api/confirm).
    Serve,

    /// Resume a saved conversation. With no id, lists the saved conversations
    /// (stored under .ciabatta/ai/conversations/) so you can pick one.
    Resume {
        /// The conversation id to resume (see `ciabatta ai resume` with no id).
        id: Option<String>,
    },

    /// Report what changed in the repo over the past N days (default 7) by
    /// summarizing git history with the assistant.
    Report {
        /// How many days back to look (default 7).
        days: Option<u64>,

        /// Also save the report as a PDF. Give a path, or pass the flag alone
        /// to write ciabatta-report-<date>.pdf in the current directory.
        #[arg(long, value_name = "FILE", num_args = 0..=1, default_missing_value = "")]
        pdf: Option<String>,
    },

    /// Add your own architecture tag to the mind map, then let the assistant do
    /// a quick pass to connect the files that belong to it.
    Tag {
        /// The tag / architecture name (e.g. auth, frontend, cli).
        name: String,

        /// An optional one-line description of what this architecture is.
        #[arg(name = "DESCRIPTION", trailing_var_arg = true)]
        description: Vec<String>,
    },

    /// Delete a saved conversation by id (see `ciabatta ai resume` for the list).
    Delete {
        /// The conversation id to delete.
        id: String,
    },

    /// Delete every saved conversation for this project. Prompts for
    /// confirmation unless --yes is given.
    Clear {
        /// Skip the confirmation prompt.
        #[arg(long, short)]
        yes: bool,
    },

    /// Ship a task to the assistant to complete behind the scenes. It runs the
    /// full agent loop autonomously (auto-accept mode) and records the result.
    Ship {
        /// The task to complete. Everything after `ship` is captured. Omit when
        /// using --todo.
        #[arg(name = "TASK", trailing_var_arg = true)]
        task: Vec<String>,

        /// Ship the text of this personal todo (see `ciabatta todo`) instead of
        /// a literal task; the todo is marked done if the job succeeds.
        #[arg(long, value_name = "ID")]
        todo: Option<u64>,
    },

    /// List background AI tasks and their status (see `ciabatta ai ship`).
    Jobs,

    /// Burn-in: traverse the codebase, determine its architecture parts, and
    /// build the mind map in one pass. Watch it happen live in the browser.
    ///
    /// The assistant first surveys the file tree to name the architectures,
    /// then reads files batch by batch and tags each into the map. Tags apply
    /// immediately by default; use --review to queue every tag for your
    /// confirmation instead (shown as ghost nodes on the map).
    BurnIn {
        /// Queue tags as pending proposals for review instead of applying
        /// them to the map immediately.
        #[arg(long)]
        review: bool,

        /// Analyze at most N files (useful for a quick first pass).
        #[arg(long, value_name = "N")]
        limit: Option<usize>,
    },
}

#[derive(Subcommand, Debug)]
pub enum DaemonCommand {
    /// Run the daemon in the foreground. This is what the automatic background
    /// start invokes; run it yourself to watch the log live or debug a daemon
    /// that won't come up.
    Serve {
        /// Port to listen on. Defaults to CIABATTA_DAEMON_PORT; unset, 80 is tried
        /// first, then 8099.
        #[arg(short = 'p', long)]
        port: Option<u16>,
    },

    /// Show whether the daemon is running, and where.
    Status,

    /// Stop the running daemon. Background work it owns (watch sessions,
    /// runs) stops with it.
    Stop,

    /// Stop the daemon if it's running, then start a fresh one.
    Restart {
        /// Port for the new daemon.
        #[arg(short = 'p', long)]
        port: Option<u16>,
    },

    /// Print the daemon log (~/.ciabatta/daemon.log).
    Logs {
        /// Show only the last N lines.
        #[arg(short = 'n', long, default_value_t = 200)]
        lines: usize,

        /// Follow the log as it grows, like `tail -f`.
        #[arg(short = 'f', long)]
        follow: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum ConfigCommand {
    /// Show the current resolved configuration.
    Show,
    /// Show documentation on the config file format and available options.
    #[command(name = "reference", alias = "ref")]
    Reference,

    /// Convert this checkout's TOML config files to YAML.
    ///
    /// Ciabatta reads both, so this is optional — but YAML is what it writes
    /// and documents from 0.2.0. Every `.ciabatta/` at or below the workspace
    /// root is converted: the project config, its workflows, and any flowchart
    /// files. The originals are left in place for you to delete once you're
    /// happy with the result.
    Migrate {
        /// Show what would be converted without writing anything.
        #[arg(long)]
        dry_run: bool,

        /// Migrate this directory instead of the discovered workspace root.
        #[arg(long, value_name = "DIR")]
        path: Option<std::path::PathBuf>,
    },
}

#[derive(Subcommand, Debug)]
pub enum ConfigureCommand {
    /// Analyze the project and suggest workflows for pushing to registries.
    Auto {
        /// Apply every suggestion without prompting.
        #[arg(long)]
        yes: bool,
    },
}

/// Parse `-e KEY=VALUE` flags into a HashMap.
/// The token after which a workflow run's arguments are its own rather than
/// ciabatta's: `ciabatta build --force ... --target=arm64 region=eu`.
pub const CUSTOM_ARGS_MARKER: &str = "...";

/// The names a run's custom arguments set, comma-separated, so the reports
/// can tell an argument from the same variable set any other way. Set by
/// [`apply_custom_args`] alone; an inherited one says nothing about this run.
pub const CUSTOM_ARGS_VAR: &str = "CIABATTA_ARGS";

/// Those of [`CUSTOM_ARGS_VAR`] that replaced a value already set — in the
/// shell, by `-e`, or by the launcher — so the report can say an argument beat
/// the terminal. The terminal's value itself is gone by then.
pub const CUSTOM_ARGS_OVERRODE_VAR: &str = "CIABATTA_ARGS_OVERRODE";

/// Split argv at the first `...`: ciabatta's own arguments before it, the
/// workflow's custom arguments after.
///
/// Done before clap sees anything, so a custom `--force` after the marker is
/// the workflow's and never ciabatta's — the marker is the one boundary both
/// sides can rely on.
pub fn split_custom_args<I>(argv: I) -> (Vec<std::ffi::OsString>, Vec<String>)
where
    I: IntoIterator<Item = std::ffi::OsString>,
{
    let mut ours = Vec::new();
    let mut custom = Vec::new();
    let mut after = false;
    for arg in argv {
        if after {
            custom.push(arg.to_string_lossy().into_owned());
        } else if arg == CUSTOM_ARGS_MARKER {
            after = true;
        } else {
            ours.push(arg);
        }
    }
    (ours, custom)
}

/// Turn custom arguments into the variables steps see.
///
/// ```text
/// --target=arm64   TARGET=arm64
/// --target arm64   TARGET=arm64
/// --verbose        VERBOSE=true
/// region=eu        REGION=eu
/// ```
///
/// Names are upper-cased, with `-` and `.` becoming `_`, so `--dry-deploy`
/// arrives as `$DRY_DEPLOY`. An argument is just a variable set from the
/// command line, so it satisfies `required_env` like any other. A bare word with no name is refused
/// rather than guessed at: positional meaning is exactly what a variable can't
/// carry.
pub fn parse_custom_args(
    args: &[String],
) -> anyhow::Result<std::collections::BTreeMap<String, String>> {
    let mut out = std::collections::BTreeMap::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let (name, value) = if let Some(flag) = arg.strip_prefix("--").or(arg.strip_prefix('-')) {
            match flag.split_once('=') {
                Some((name, value)) => (name.to_string(), value.to_string()),
                // `--name value`, when what follows isn't another flag.
                None => match args.get(i + 1).filter(|next| !next.starts_with('-')) {
                    Some(next) if !next.contains('=') => {
                        i += 1;
                        (flag.to_string(), next.clone())
                    }
                    _ => (flag.to_string(), "true".to_string()),
                },
            }
        } else if let Some((name, value)) = arg.split_once('=') {
            (name.to_string(), value.to_string())
        } else {
            anyhow::bail!(
                "Custom argument '{arg}' has no name. After `...`, write `--name=value`, \
                 `--name value`, `--flag`, or `name=value` — each becomes \
                 the variable <NAME> for the workflow's steps."
            );
        };
        out.insert(custom_arg_var(&name)?, value);
        i += 1;
    }
    Ok(out)
}

/// Layer a run's custom arguments over its environment: they were typed for
/// this run, so they beat everything, the terminal included. Records their
/// names in [`CUSTOM_ARGS_VAR`] (and those that replaced a terminal value in
/// [`CUSTOM_ARGS_OVERRODE_VAR`]), dropping any such record inherited from an
/// outer run.
pub fn apply_custom_args(
    env: &mut std::collections::HashMap<String, String>,
    args: &[String],
) -> anyhow::Result<()> {
    let vars = parse_custom_args(args)?;
    env.remove(CUSTOM_ARGS_VAR);
    env.remove(CUSTOM_ARGS_OVERRODE_VAR);
    let names: Vec<&str> = vars.keys().map(String::as_str).collect();
    let overrode: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| env.get(*name).is_some_and(|v| !v.trim().is_empty()))
        .collect();
    for (var, list) in [
        (CUSTOM_ARGS_VAR, &names),
        (CUSTOM_ARGS_OVERRODE_VAR, &overrode),
    ] {
        if !list.is_empty() {
            env.insert(var.to_string(), list.join(","));
        }
    }
    env.extend(vars);
    Ok(())
}

/// The names in `env` that a custom argument set.
pub fn custom_arg_names(env: &std::collections::HashMap<String, String>) -> Vec<&str> {
    names_in(env, CUSTOM_ARGS_VAR)
}

/// The names in `env` that a custom argument set over a terminal value.
pub fn custom_arg_overrides(env: &std::collections::HashMap<String, String>) -> Vec<&str> {
    names_in(env, CUSTOM_ARGS_OVERRODE_VAR)
}

fn names_in<'a>(env: &'a std::collections::HashMap<String, String>, var: &str) -> Vec<&'a str> {
    env.get(var)
        .map(|names| names.split(',').filter(|n| !n.is_empty()).collect())
        .unwrap_or_default()
}

/// `dry-deploy` → `DRY_DEPLOY`.
pub fn custom_arg_var(name: &str) -> anyhow::Result<String> {
    let normalized: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '-' | '.' => '_',
            c => c.to_ascii_uppercase(),
        })
        .collect();
    anyhow::ensure!(
        !normalized.is_empty()
            && normalized
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_'),
        "'{name}' can't be a custom argument name — use letters, digits, '-' and '_'."
    );
    Ok(normalized)
}

pub fn parse_env_flags(
    flags: &[String],
) -> anyhow::Result<std::collections::HashMap<String, String>> {
    let mut map = std::collections::HashMap::new();
    for flag in flags {
        let (k, v) = flag
            .split_once('=')
            .ok_or_else(|| anyhow::anyhow!("Invalid env flag '{}': expected KEY=VALUE", flag))?;
        map.insert(k.to_string(), v.to_string());
    }
    Ok(map)
}

#[derive(Subcommand, Debug)]
pub enum PythonCommand {
    /// Write the library as a wheel (`ciabatta_py-<version>-py3-none-any.whl`,
    /// the `ciabatta-py` distribution), to install with pip yourself or
    /// publish to a package index.
    Wheel {
        /// The directory to write it into.
        #[arg(short, long, value_name = "DIR", default_value = ".")]
        out: std::path::PathBuf,
    },
    /// pip-install the library into a Python: `<python> -m pip install` of
    /// the wheel. Anything after `--` goes to pip (`-- --user`).
    Install {
        /// The interpreter to install into — `python3.12`, a virtualenv's
        /// `bin/python`, `py -3.9`'s path on Windows. Defaults to `python3`
        /// (`python` on Windows).
        #[arg(long, value_name = "PYTHON")]
        python: Option<String>,
        /// Extra arguments for pip.
        #[arg(last = true, value_name = "PIP_ARGS")]
        pip_args: Vec<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum ExecutorCommand {
    /// Run workflows for other machines.
    ///
    /// Advertises this machine on the local network (mDNS) and prints its
    /// address and a pairing code. Add it on the remote cache's Executors page
    /// — it's listed there when the cache is on the same network — or enter
    /// the address and code by hand. Once paired it takes jobs from that cache
    /// one at a time: clones the repository at the job's commit, runs the
    /// workflow, streams the log back, and returns the steps' declared
    /// outputs. The pairing is remembered across restarts.
    Start {
        /// What the executor is called on the cache (and what --offload-to
        /// names). Defaults to the host name.
        #[arg(long)]
        name: Option<String>,

        /// The port to listen on for pairing.
        #[arg(long, default_value_t = crate::oven::DEFAULT_PORT)]
        port: u16,

        /// Where the executor keeps its identity and pairing. Defaults to
        /// ~/.ciabatta/oven. A second executor on the same machine needs its
        /// own — it is a different executor, with a pairing of its own.
        #[arg(long, value_name = "DIR")]
        dir: Option<std::path::PathBuf>,

        /// Where repositories and job checkouts go. Defaults to <dir>/work.
        #[arg(long, value_name = "DIR")]
        work_dir: Option<std::path::PathBuf>,

        /// Only build repositories whose URL matches (repeatable; globs
        /// allowed, e.g. `git@github.com:my-org/*`). Without it, any
        /// repository a cache user offloads is built.
        #[arg(long = "allow-repo", value_name = "URL")]
        allow_repo: Vec<String>,

        /// Don't advertise on the network; add it by address instead.
        #[arg(long)]
        no_mdns: bool,

        /// Don't verify the remote cache's TLS certificate.
        #[arg(long)]
        insecure: bool,

        /// Forget the cache it was paired with, and wait to be paired again.
        #[arg(long)]
        unpair: bool,

        /// Run jobs with the executor's own environment. By default each job
        /// gets its user's login-shell environment (`~/.profile`,
        /// `~/.bashrc`), so tools like rustup's `cargo` are on its PATH.
        #[arg(long)]
        no_login_env: bool,

        /// Clone every job afresh and delete it afterwards. By default each
        /// repository keeps one warm checkout between jobs: it's reset to the
        /// job's commit, but git-ignored files (`target/`, `node_modules/`)
        /// and the local step cache are kept, so builds pick up where the
        /// last job left off.
        #[arg(long)]
        fresh_checkouts: bool,
    },
    /// The executors paired with this project's remote cache that are online
    /// now, with what each is doing and for how long.
    #[command(visible_alias = "ls")]
    List {
        /// Offline executors too.
        #[arg(long)]
        all: bool,
    },
    /// What an executor is doing — its job, if it has one — and when it was
    /// last online.
    Status {
        /// Its name on the cache (or the start of its id).
        name: String,
    },
    /// Cancel the job an executor is running. It stays paired and takes the
    /// next one.
    Stop {
        /// Its name on the cache (or the start of its id).
        name: String,
    },
    /// Unpair an executor from the cache. It waits to be paired again.
    #[command(visible_alias = "rm")]
    Remove {
        /// Its name on the cache (or the start of its id).
        name: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum OffloadCommand {
    /// Recent offloaded jobs for this project.
    #[command(visible_alias = "ls")]
    List {
        /// Every project's jobs, not only this one's.
        #[arg(long)]
        all: bool,
    },
    /// Follow a job's log from the start, and fetch its outputs when it ends.
    Logs { id: u32 },
    /// Download a finished job's outputs into the offload directory.
    Fetch { id: u32 },
    /// Stop a job: a queued one at once, a running one within seconds.
    Cancel { id: u32 },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workflow_args(argv: &[&str]) -> WorkflowArgs {
        match Cli::try_parse_from(argv).expect("parses").command {
            Commands::Workflow(args) => args,
            other => panic!("expected a workflow, got {other:?}"),
        }
    }

    #[test]
    fn custom_arguments_after_the_marker_become_variables() {
        let argv = [
            "ciabatta",
            "build",
            "--force",
            "...",
            "--target=arm64",
            "--region",
            "eu",
            "--verbose",
            "dry-deploy=1",
        ]
        .map(std::ffi::OsString::from);
        let (ours, custom) = split_custom_args(argv);
        assert_eq!(
            ours,
            ["ciabatta", "build", "--force"].map(std::ffi::OsString::from)
        );

        let vars = parse_custom_args(&custom).unwrap();
        assert_eq!(vars["TARGET"], "arm64");
        assert_eq!(vars["REGION"], "eu");
        assert_eq!(vars["VERBOSE"], "true");
        assert_eq!(vars["DRY_DEPLOY"], "1");
        assert_eq!(vars.len(), 4);

        // They override what was there, and only they are named as arguments
        // — an inherited record of an outer run's arguments is dropped.
        let mut env = std::collections::HashMap::from([
            ("TARGET".to_string(), "x86".to_string()),
            (CUSTOM_ARGS_VAR.to_string(), "OUTER".to_string()),
        ]);
        apply_custom_args(&mut env, &custom).unwrap();
        assert_eq!(env["TARGET"], "arm64");
        assert_eq!(custom_arg_overrides(&env), ["TARGET"]);
        assert_eq!(
            custom_arg_names(&env),
            ["DRY_DEPLOY", "REGION", "TARGET", "VERBOSE"]
        );
        apply_custom_args(&mut env, &[]).unwrap();
        assert!(custom_arg_names(&env).is_empty());
        assert!(custom_arg_overrides(&env).is_empty());

        assert!(parse_custom_args(&["positional".to_string()]).is_err());
        assert!(parse_custom_args(&["--bad$name".to_string()]).is_err());
    }

    #[test]
    fn env_profile_accepts_both_spellings() {
        for flag in ["--env-profile", "--env_profile"] {
            let args = workflow_args(&["ciabatta", "workflow", "build", flag, "staging"]);
            assert_eq!(args.env_profile.as_deref(), Some("staging"));
        }
    }

    #[test]
    fn a_run_prints_plain_text_unless_something_else_is_asked_for() {
        let viz = |argv: &[&str], env| workflow_args(argv).viz_from(env, true).unwrap();
        assert_eq!(viz(&["ciabatta", "workflow", "build"], None), Viz::Terminal);
        assert_eq!(
            viz(&["ciabatta", "workflow", "build", "--tui"], None),
            Viz::Tui
        );
        assert_eq!(
            viz(&["ciabatta", "workflow", "build", "--gui"], None),
            Viz::Gui
        );
        assert_eq!(
            viz(&["ciabatta", "workflow", "build", "--viz", "tui"], None),
            Viz::Tui
        );
    }

    #[test]
    fn no_tui_still_means_plain() {
        // Scripts and CI jobs that already pass it must keep getting plain
        // output, alongside --tui and over CIABATTA_VIZ alike.
        let viz = |argv: &[&str], env| workflow_args(argv).viz_from(env, true).unwrap();
        assert_eq!(
            viz(&["ciabatta", "workflow", "build", "--no-tui"], None),
            Viz::Terminal
        );
        assert_eq!(
            viz(
                &["ciabatta", "workflow", "build", "--no-tui", "--tui"],
                None
            ),
            Viz::Terminal
        );
        assert_eq!(
            viz(&["ciabatta", "workflow", "build", "--no-tui"], Some("tui")),
            Viz::Terminal
        );
    }

    #[test]
    fn ciabatta_viz_sets_the_default_and_a_flag_overrides_it() {
        let args = workflow_args(&["ciabatta", "workflow", "build"]);
        assert_eq!(args.viz_from(Some("tui"), true).unwrap(), Viz::Tui);
        assert_eq!(args.viz_from(Some("GUI"), true).unwrap(), Viz::Gui);
        assert_eq!(
            args.viz_from(Some("terminal"), true).unwrap(),
            Viz::Terminal
        );
        assert_eq!(args.viz_from(Some(""), true).unwrap(), Viz::Terminal);
        let gui = workflow_args(&["ciabatta", "workflow", "build", "--gui"]);
        assert_eq!(gui.viz_from(Some("tui"), true).unwrap(), Viz::Gui);
    }

    #[test]
    fn ciabatta_viz_is_ignored_with_nobody_at_the_terminal() {
        // CI, a pipe, or a run nested in another run's step.
        let args = workflow_args(&["ciabatta", "workflow", "build"]);
        assert_eq!(args.viz_from(Some("tui"), false).unwrap(), Viz::Terminal);
        assert_eq!(args.viz_from(Some("gui"), false).unwrap(), Viz::Terminal);
        // An explicit flag is still honoured: it was typed for this run.
        let tui = workflow_args(&["ciabatta", "workflow", "build", "--tui"]);
        assert_eq!(tui.viz_from(None, false).unwrap(), Viz::Tui);
    }

    #[test]
    fn an_unknown_ciabatta_viz_is_an_error() {
        let args = workflow_args(&["ciabatta", "workflow", "build"]);
        let err = args.viz_from(Some("fancy"), true).unwrap_err();
        assert!(err.to_string().contains("terminal, tui or gui"), "{err}");
    }
}

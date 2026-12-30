<div align="center" style="margin: 24px 0;">
  <a href="https://forsyth-creations.github.io/Ciabatta/" style="display: inline-block; padding: 12px 28px; background: linear-gradient(135deg, #d97742, #b5562b); color: #fff; font-family: 'Segoe UI', sans-serif; font-size: 18px; font-weight: 600; text-decoration: none; border-radius: 8px; box-shadow: 0 4px 10px rgba(0,0,0,0.15);">
    🍞 Ciabatta
  </a>
</div>

**Monorepo orchestration and artifact publishing.**

Ciabatta is a fast, cross-platform CLI that does two jobs, from one declarative
YAML file.

It **orchestrates a monorepo**: every package opts in with `ciabatta init --lib`
and declares who owns it, what its workflows do, and which other packages they
need. `ciabatta build` then resolves _one_ graph across the whole repo and shows
you exactly what will run, in what order, and where each node came from.

And it **publishes artifacts** to common registries — Nexus (raw, **npm**, and
**PyPI**), S3, Artifactory, Docker, and ECR. It picks up branch / commit / tag /
build-number metadata from whatever CI system you run on, runs multiple publish
jobs in parallel, and shows progress in a friendly terminal UI. Publishing is
also just a step on the graph, so a build that ends in a push is one command.

```
   _____ _       _           _   _
  / ____(_)     | |         | | | |
 | |     _  __ _| |__   __ _| |_| |_ __ _
 | |    | |/ _` | '_ \ / _` | __| __/ _` |
 | |____| | (_| | |_) | (_| | |_| || (_| |
  \_____|_|\__,_|_.__/ \__,_|\__|\__\__,_|
```

## Why Ciabatta

- **Every script is discoverable, described, and owned.** `ciabatta list` shows
  every workflow in the monorepo, what it does, and who to ask — so nobody has
  to open six packages to find out what `build.sh` is for.
- **Cross-package dependencies are declared, not remembered.** A package that
  needs another's generated protobufs says so once; ciabatta runs them in the
  right order, every time, and _draws you the graph_ before it starts.
- **Missing toolchains are named up front.** Declare what a step needs, and a
  missing `protoc` is reported before the build starts, with the install command
  your repo wrote down — not as "command not found" ten minutes in.
- **Nothing hangs the graph.** Long-running steps get a `timeout`; a process
  the run only needs up (a dev server, a mock API) goes in `background:`, where
  nothing waits for it and it stops when the run does.
- **One config, many registries.** Describe your registries once in
  `.ciabatta/ciabatta.yaml`; a workflow step publishes to any of them.
- **CI-aware.** Automatically resolves `CIABATTA_BRANCH`, `CIABATTA_COMMIT`,
  `CIABATTA_TAG`, and `CIABATTA_BUILD_NUMBER` from GitLab, GitHub Actions,
  Jenkins, CircleCI, Azure DevOps, or Bitbucket — and lets you template them
  into publish paths.
- **Parallel with live progress.** Independent branches of a graph run at once,
  scheduled against their real dependencies. Runs print plain text; add `--tui`
  for the `ratatui` live view (every step down the left, its output on the
  right), or `--gui` for the browser — or set `CIABATTA_VIZ=tui|gui` to make
  either the default.
- **Push _and_ pull.** Because Ciabatta knows where things live, it can fetch
  artifacts back down, not just upload them — and a pull step names the push it
  mirrors rather than repeating it.
- **Bring your own auth.** Login is handled by your own scripts — Ciabatta just
  makes the resolved variables available to them as environment variables.
- **Truly drop-in.** Linux builds are statically linked (musl), so there is no
  glibc version requirement: download, extract, run, on any distro.

## Installation

### One line

**Linux / macOS**

```bash
curl -fsSL https://forsyth-creations.github.io/Ciabatta/install.sh | sh
```

**Windows** (PowerShell)

```powershell
irm https://forsyth-creations.github.io/Ciabatta/install.ps1 | iex
```

Both install into a directory you own — `~/.local/bin`, or
`%LOCALAPPDATA%\Programs\ciabatta` on Windows — so `ciabatta self update` can
replace the binary later without sudo. Rerunning the installer updates an
existing copy in place; if that copy is somewhere you can't write (an older
install into `/usr/local/bin`, say), `install.sh` offers to move it into
`~/.local/bin` and removes the old one. `--move` says yes without asking.

To pin a version, `sh` needs `-s --` before the options — everything after that
goes to the installer rather than to `sh`:

```bash
curl -fsSL https://forsyth-creations.github.io/Ciabatta/install.sh | sh -s -- --version 0.3.0
curl -fsSL https://forsyth-creations.github.io/Ciabatta/install.sh | sh -s -- --list
curl -fsSL https://forsyth-creations.github.io/Ciabatta/install.sh | sh -s -- --dir ~/bin
```

`iex` has the same problem and the same shape of fix — turn the script into a
block so you can call it with arguments:

```powershell
& ([scriptblock]::Create((irm https://forsyth-creations.github.io/Ciabatta/install.ps1))) -Version 0.3.0
& ([scriptblock]::Create((irm https://forsyth-creations.github.io/Ciabatta/install.ps1))) -List
```

| Option                           | What it does                                                           |
| -------------------------------- | ---------------------------------------------------------------------- |
| `--version VERSION` / `-Version` | Install that release (`0.3.0`, `v0.3.0`, or `latest`).                 |
| `--dir DIR` / `-Dir`             | Install there instead of the default.                                  |
| `--move`                         | Move an install you can't write to into `~/.local/bin` without asking. |
| `--list` / `-List`               | Print the available versions and exit.                                 |
| `-Unattended`                    | Windows: don't prompt; fetch PortableGit if there's no Git Bash.       |
| `--help`                         | Usage.                                                                 |

`CIABATTA_VERSION` and `CIABATTA_INSTALL_DIR` do the same thing for callers that
find environment variables easier to set; an explicit flag wins over them.

Both installers, and the `install.sh` / `install.ps1` inside each release
archive, also add **`oven`** as a shorter name for `ciabatta` — `oven build` is
`ciabatta build`. On Linux and macOS it's a symlink beside the binary; on
Windows it's an `oven.cmd` shim. An existing `oven` that isn't ciabatta's is
left alone. `cargo install` doesn't create it; add `alias oven=ciabatta` to
your shell profile instead.

### From crates.io

```bash
cargo install ciabatta
```

### Pre-built binaries

Download the archive for your platform from the
[latest release](https://github.com/forsyth-creations/ciabatta/releases/latest).
Each archive includes an install script that puts the binary on your `PATH`.

**Linux / macOS**

```bash
tar xzf ciabatta-linux-x86_64.tar.gz
./install.sh                  # installs to ~/.local/bin
./install.sh ~/.local/bin     # or pick your own directory
```

**Windows** (PowerShell)

```powershell
Expand-Archive ciabatta-windows-x86_64.zip
.\install.ps1                 # installs to %LOCALAPPDATA%\Programs\ciabatta and adds it to your PATH
.\install.ps1 -InstallDir C:\tools\ciabatta   # or pick your own directory
```

Builds are published for Linux (x86_64 / aarch64, static), macOS
(x86_64 / aarch64), and Windows (x86_64).

### Windows: Git Bash

Workflow steps are POSIX shell, so on Windows ciabatta runs them with **Git
Bash**. It finds one without it having to be on `PATH`, looking in this order:

1. `CIABATTA_SHELL`, if set, the full path of the `bash.exe` to use;
2. `git\bin\bash.exe` beside `ciabatta.exe`, a private PortableGit;
3. the Git Bash belonging to the `git` on your `PATH`;
4. Git for Windows' usual install locations (`%ProgramFiles%\Git`,
   `%LOCALAPPDATA%\Programs\Git`);
5. any other `bash.exe` / `sh.exe` on `PATH`, except WSL's
   `System32\bash.exe`, which would run the step inside Linux.

Steps run with Git's `usr\bin` and `bin` first on `PATH`, as in a Git Bash
terminal, so `bash`, `grep` and `find` are the Unix ones.

When neither installer finds one, it offers to install Git for Windows with
`winget` or to download a private [PortableGit](https://github.com/git-for-windows/git/releases)
(about 60 MB, checksum-verified) into the install directory, where nothing else
sees it. `-Unattended` (or `CIABATTA_UNATTENDED=1`) skips the question and
takes PortableGit. PortableGit is Git for Windows, distributed under the GPLv2
with its source at the link above.

## Quick start

**A monorepo:**

```bash
# 1. In each package, opt in
cd packages/proto && ciabatta init --lib --owner "Grace" \
    --description "Shared protobuf definitions" --workflow generate
cd ../api      && ciabatta init --lib --owner "Ada" \
    --description "Public REST API" --depends-on proto:generate

# 2. See everything the repo can do, and who owns it
ciabatta list -v
ciabatta list -s proto        # ...or search

# 3. See the graph before you run it
ciabatta build --graph

# 4. Walk every step without side effects
ciabatta build --dry-run

# 5. Run it, from anywhere in the repo
ciabatta build
```

**A single project publishing artifacts:**

```bash
# 1. Scaffold a .ciabatta/ directory with a starter config
ciabatta init --ci github

# 2. See what there is to run
ciabatta list

# 3. Walk every step without side effects
ciabatta release --dry-run

# 4. Publish for real
ciabatta release

# 5. Just the publishing steps, skipping the builds
ciabatta release --filter kind:push
```

Ciabatta discovers your project by walking up to find the `.ciabatta/`
directory; the directory **above** it is treated as the project root that
artifacts are published from. For workflows it goes one level further out: the
**monorepo root** is your git root, and every directory beneath it with a
`.ciabatta/ciabatta.yaml` is a sub-workspace.

## Commands

| Command                                                                | What it does                                                                                                                                                                                                                                                            |
| ---------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ciabatta <WORKFLOW>`                                                  | Run that workflow across every sub-workspace that defines one, in dependency order. `ciabatta build`, `ciabatta test`, …                                                                                                                                                |
| `ciabatta workflow <NAME>`                                             | The same thing, spelled out — for a workflow whose name collides with a command below.                                                                                                                                                                                  |
| `ciabatta dry-run [TARGET...]`                                         | What a run would reuse from the cache and what it would rebuild — and for a rebuild, exactly what changed. Runs nothing. `--diff` for the lines.                                                                                                                        |
| `ciabatta cache <init\|status\|prune\|clean>`                          | Set up and inspect the build cache. `init [WORKFLOW]` proposes inputs and outputs from what's actually in the directory and writes them into that workflow's file.                                                                                                      |
| `ciabatta remote-cache <init\|start\|login\|logout\|status\|add-user>` | Run or connect to a shared cache the whole team reads from.                                                                                                                                                                                                             |
| `ciabatta executor <start\|list\|status\|stop\|remove>`                | Run workflows for other machines (`start`: announce this one, pair it with a remote cache, take offloaded jobs one at a time), and look after the executors the cache manages. See [Offloading](#offloading).                                                           |
| `ciabatta offload <list\|logs\|fetch\|cancel>`                         | Look after jobs started with `--offload`.                                                                                                                                                                                                                               |
| `ciabatta releases <list\|push\|pull>`                                 | Versioned releases: list what's been published, or push and pull one by hand. See [Releases](#releases).                                                                                                                                                                |
| `ciabatta self update`                                                 | Update this binary from the remote cache that serves it, verified against the SHA-256 it advertises.                                                                                                                                                                    |
| `ciabatta self lint`                                                   | Compile every workflow in the workspace and list each one that's broken — a file that won't parse, a `needs`/`depends_on`/`on_error` naming something that doesn't exist, a dependency cycle, a push to an undefined registry. Exits non-zero on any (`--json` for CI). |
| `ciabatta convert --script PATH`                                       | Turn an existing script into a workflow: its tools, its variables, its outputs, and the description in its header.                                                                                                                                                      |
| `ciabatta register`                                                    | Tell the daemon this checkout exists, so it shows up in the web app's project switcher. `init` does this for you.                                                                                                                                                       |
| `ciabatta config migrate`                                              | Convert this checkout's TOML config files to YAML.                                                                                                                                                                                                                      |
| `ciabatta lsp`                                                         | Speak the Language Server Protocol on stdio, so an editor can complete and check `.ciabatta/` files. Your editor extension launches this; you don't.                                                                                                                    |
| `ciabatta list`                                                        | Every workflow in the monorepo — with descriptions, owners and dependencies. `-s TERM` to search, `-v` for steps.                                                                                                                                                       |
| `ciabatta init --lib`                                                  | Opt this package in as a sub-workspace: a `workspace:` identity plus a starter workflow.                                                                                                                                                                                |
| `ciabatta init [--ci SYSTEM]`                                          | Create a `.ciabatta/` directory with a starter publishing `ciabatta.yaml`.                                                                                                                                                                                              |
| `ciabatta configure`                                                   | Interactively add a registry — no hand-editing YAML.                                                                                                                                                                                                                    |
| `ciabatta configure auto`                                              | Analyze the project and pick publishing workflows from an interactive checklist (Docker → ECR/Nexus, Rust binaries → crates.io / S3 / Nexus).                                                                                                                           |
| `ciabatta tui` (alias `browse`)                                        | Interactive registry browser — inspect registries and walk what has been published.                                                                                                                                                                                     |
| `ciabatta analyze`                                                     | Build the project's dependency graph and open an interactive view.                                                                                                                                                                                                      |
| `ciabatta watch <command>`                                             | Run a command and stream its logs into a live, searchable web view with bookmarks and notification triggers. `--list` to see running sessions, `--attach <ID>` to tail one, `--stop <ID>` to end it, `--triage [A B]` to compare two.                                   |
| `ciabatta todo [TASK] [--global]`                                      | Task list, scoped to the project you're in — or to the global list with `--global`. With a TASK, adds it and exits; without, opens the todo page.                                                                                                                       |
| `ciabatta ai`                                                          | AI assistant — chat TUI plus a live architecture mind map.                                                                                                                                                                                                              |
| `ciabatta daemon <status\|stop\|restart\|logs>`                        | Inspect or control the background daemon.                                                                                                                                                                                                                               |
| `ciabatta config show`                                                 | Print the resolved configuration.                                                                                                                                                                                                                                       |
| `ciabatta config reference`                                            | Show documentation on the config format and options.                                                                                                                                                                                                                    |

Useful flags on `push` / `pull`:

- `-e, --env KEY=VALUE` — set a variable. **Command-line values always override
  CI-derived ones.** Repeatable.
- `--dry-run` — show what would happen without publishing or fetching.
- `--no-tui` — disable the TUI and stream plain progress to stdout (ideal for CI).
- `-c, --config PATH` — use a specific config file instead of discovery.

Useful flags on any workflow (`ciabatta build`, `ciabatta release`, …):

- `--graph` — print the graph and stop. Nothing runs.
- `--dry-run` — walk every step, executing none of them.
- `--only MEMBER` — start from one sub-workspace. Its dependencies still come
  along, so the result stays correct. Repeatable.
- **From inside a package, a run is scoped to it.** `cd packages/api &&
ciabatta build` is `ciabatta build --only api`, as long as that package
  defines `build` itself (it says so on stderr). `--all` runs the whole
  monorepo's graph anyway.
- `--solo` — don't follow dependencies out of what you selected, for when
  everything upstream is already built.
- `-e, --env KEY=VALUE` — set a variable for every step. Repeatable.
- `--offload` — run it on an oven executor instead, through the remote cache;
  `--offload-to NAME` picks the executor, `--offload-tag TAG` one tagged for
  the job. See [Offloading](#offloading).
- `--diagnostics` — once the run is over, say where the time went: compiling
  the graph, deciding what to reuse, waiting on steps, storing results, and
  what the cache was doing meanwhile. For a run that is slower than its steps.
- `--release VERSION` — the release a `kind: release-pull` step fetches (and a
  push publishes, unless the step names a version). Sets `CIABATTA_RELEASE`.
- `--viz terminal|tui|gui` — how to show the run. Defaults to `CIABATTA_VIZ`,
  then to `terminal`. `CIABATTA_VIZ` only applies with someone at the terminal:
  piped, in CI or nested in another run's step, runs print plain text.
- `--tui` — run inside the live terminal UI (`--viz tui`): steps on the left
  with a status emoji each, the selected one's output on the right. Arrow keys
  pick a step (or click one), the mouse wheel scrolls its output (scrolling up holds the view
  still; scroll to the bottom or press `f` to follow again), `s` cycles
  the order: run order, by name, or by name with completed steps last. `w`
  narrows the step list to give the output more room.
- `--no-tui` — plain progress, whatever `CIABATTA_VIZ` says (`--viz terminal`).
- `--gui` — watch the graph run live in a browser instead of the terminal
  (`--viz gui`).

Global flags (any command):

- `--debug` — enable debug logging to stderr. You can also set `CIABATTA_DEBUG=1`,
  or `CIABATTA_LOG=ciabatta=trace` for finer control.

When a push step's `artifact` is a **directory**, Ciabatta uploads each file in
it individually, recreating the folder structure under the step's
`publish_path` (creating sub-folders in the registry as needed) — so
`artifact: frontend/dist` publishes the whole `dist` tree.

In the `ciabatta tui` browser, press `e` on a registry to **explore** its remote
contents — navigate folders and see which artifacts already exist, which is handy
when deciding on a `publish_path`.

## Monorepos

A monorepo accumulates scripts nobody owns, publishing to places nobody
remembers, quietly depending on each other in ways nobody wrote down. Ciabatta's
answer is that each package declares three things — **who owns it**, **what its
workflows do**, and **which other packages they need** — and everything else
follows from that.

### Opting a package in

```bash
cd packages/api
ciabatta init --lib --owner "Ada" --description "Public REST API" \
              --depends-on proto:generate
```

That writes a `workspace:` identity into `packages/api/.ciabatta/ciabatta.yaml`:

```yaml
workspace:
  name: api
  description: Public REST API
  owner: Ada
  depends_on: [proto:generate] # what this package needs first
  tags: [backend]
  requires: [cargo] # tools every workflow here needs on PATH
```

`description` and `owner` aren't decoration — they're what `ciabatta list` shows
everyone else, so `init --lib` defaults the owner to your git user and nags you
if either is blank.

### Workflows

One file per workflow, in `.ciabatta/workflows/`. The **filename is the
workflow name**, and every package that defines a workflow of that name joins
the same graph.

```yaml
# packages/api/.ciabatta/workflows/build.yaml
description: Compile the API service
owner: Ada
needs: [proto:generate] # cross-package deps for this workflow
required_env: [API_TOKEN] # refuse to start unless set
env_file: .env # relative to this package (and the default)
env_default: .env.default # the checked-in template .env comes from

steps:
  - name: compile
    description: Build the release binary
    run: cargo build --release
    requires: [cargo, protoc] # tools this step needs
    timeout: 10m
    retries: 1

  - name: publish
    description: Publish the binary to Nexus
    kind: push # the built-in registry transfer
    needs: [compile]
    registry: nexus # a name from `registries:`
    artifact: target/release/api
    publish_path: "api/{CIABATTA_BRANCH}/{CIABATTA_COMMIT}/api"
```

Steps run **from their own package's directory**, with the run's `.env`
variables in scope, so scripts work exactly as they do when you run them by
hand. A `run:` goes through `sh -e -c`, so a multi-line command stops at the
first line that fails and the step fails with it — end a line with `|| true`
when it's allowed to fail. (A `script:` file runs as `bash <file>` and keeps
its own `set -e` or not.) (A `workspace.env` table of values in `ciabatta.yaml` is deprecated as of
0.6.4 and prints a note: values belong in the `.env` template or a profile, and
names in each workflow's `env:` list.)

### One graph, drawn before it runs

```console
$ ciabatta build --graph
Workflow 'build' — 4 step(s) across 3 sub-workspace(s), in 4 wave(s)
Root: /home/ada/monorepo

  wave 1 — runs in parallel
  └─ proto:codegen
        Emit Rust + TS stubs into gen/
        from proto (packages/proto), owner Grace

  wave 2 — runs in parallel
  └─ api:compile  [1 retries]
        Build the release binary
        from api (packages/api), owner Ada
        after proto:codegen
        needs tools cargo, protoc
  ...
```

Every node says which package it came from and who owns it. `--dry-run` walks
the same graph and prints each command without executing it; `--gui` streams it
into a live browser view.

Dependencies are declared in two places, and both accept the same spelling:

| Spelling                      | Means                                                               |
| ----------------------------- | ------------------------------------------------------------------- |
| `depends_on` in `[workspace]` | Applies to **every** workflow in the package.                       |
| `needs` in a workflow file    | Applies to that workflow only.                                      |
| `"common"`                    | That package's workflow _of the same name_. Skipped if it has none. |
| `"proto:generate"`            | Exactly that workflow. An error if it doesn't exist.                |
| `"self:codegen"`              | Another workflow in the same package.                               |

A cycle is refused with the loop spelled out, rather than deadlocking.

### Missing toolchains, answered

Declare install instructions once at the monorepo root:

```yaml
# .ciabatta/ciabatta.yaml at the repo root
workspace:
  umbrella: true # the root is shared settings, not a package

toolchain:
  protoc:
    hint: brew install protobuf
    check: protoc --version # optional: smarter than a PATH lookup
    description: Protocol buffer compiler
```

Every tool a graph requires is checked **before the first step runs**, and all
the missing ones are reported together:

```console
$ ciabatta build
Missing 1 build tool(s):
  • protoc — needed by web:bundle
    install it with: brew install protobuf
```

### Steps that would otherwise hang

| Setting                    | What it does                                                                                                                                                                                               |
| -------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `timeout = "10m"`          | Kills the step — and everything it spawned — past the limit, marks it failed, and **lets the rest of the graph carry on**.                                                                                 |
| `retries = 2`              | Extra attempts for a flaky step. A timeout isn't retried — it's stuck, not flaky.                                                                                                                          |
| `continue_on_error = true` | Its failure skips its dependents but doesn't stop the run.                                                                                                                                                 |
| `warn_on_error = true`     | Its failure is reported as a **warning**: its dependents still run, and the run still succeeds. For a stage worth hearing about but not worth stopping for — a linter being phased in, an optional upload. |
| `tty = true` | Gives the command a **terminal** to print to, not a pipe, for a tool that prints less without one: `expo start` only shows its QR code in a terminal. It still can't read keys. No effect on Windows. |

A run that tolerated failures still **fails**, and reports every one of them at
the end — tolerating a failure is not hiding it.

### Stale workflows

A repository records everything about a workflow except the thing that says
whether it still works: when anybody last ran it. Somebody adds
`deploy-staging`, the staging environment goes away, and the workflow stays —
listed, documented, apparently runnable, and broken in a way nobody finds until
they try.

So every run writes down what it ran, how it went and how long it took, and
anything past `stale_after` is flagged:

```yaml
# .ciabatta/ciabatta.yaml, at the monorepo root
workspace:
  stale_after: 30d # the default
```

```
$ ciabatta list
    deploy           Deploy to staging
                     last run: 94 days ago (success, 7 run(s))  ← STALE

2 workflow(s) not run in over 30 days:
  api:deploy-staging           94 days ago
Each is either worth running or worth deleting — a workflow nobody runs is
one nobody has noticed is broken.
```

**"Never run" is not the same as stale.** The history lives under
`.ciabatta/history/` and is not committed — it is observation, not
configuration, and a file every run rewrites would conflict on every merge. So a
fresh clone knows nothing, which is an absence of evidence rather than evidence
a workflow is dead, and is reported differently.

Which is why it is shared. With a [remote cache](#remote-cache) configured, each
run reports what it ran and takes back what everyone else has run — so the
question becomes "when did _anyone_ last run this". A workflow you personally
have not touched since March may be the one CI runs hourly; one nobody anywhere
has run since March is the one worth deleting. Both directions happen at the end
of a run, so `ciabatta list` never waits on the network.

The server sees every project at once, which no single checkout can, and has its
own threshold — a cache serving five teams may want to hear about a quarter of
silence where one team calls a fortnight stale:

```
$ ciabatta remote-cache status

Projects:
  api        3f2a…   412 hit / 38 miss  ·  2 stale workflow(s)

Workflows: 24 tracked, 3 not run by anyone in over 30d
  api        api:deploy-staging       94 days ago  (7 run(s) ever)
```

### Background tasks

Some things a build needs are not steps in it: a mock API the integration tests
call, a database container, a bundler in watch mode. They have to be _running_,
they never finish, and waiting for one is waiting forever. They go in the
workflow's `background:` array, beside `steps:` rather than inside it.

```yaml
# packages/mock-api/.ciabatta/workflows/serve.yaml — declared once, by whoever owns it
steps:
  - name: api
    run: node mock.js

# packages/web/.ciabatta/workflows/test.yaml — used by whoever needs it up
needs:
  - proto:generate # must finish first
background:
  - mock-api:serve # must be running; nothing waits for it

steps:
  - name: integration
    run: yarn test:integration
```

Named exactly the way `needs` names things — `"<member>"` for that
sub-workspace's workflow of this name, `"<member>:<workflow>"` for a specific
one — because they are the same kind of thing: a target that already exists,
declared once, in its own package, by whoever owns it. **The only difference
from `needs` is that a `needs` target is waited for and a `background` target is
merely started.** Its steps are started before the first wave and **gate
nothing** — no mistake in one can hold a build up. The graph draws them in a row
of their own at the bottom, under a lightning bolt, rather than in a wave.

A background target keeps the order its own steps declare among themselves — a
database has to be up before the app that talks to it — but it may not declare
workflow-level `needs`, because there is nowhere for those to run: it starts
before the first wave and waits for nothing.

Being started before wave 1 is not the same as being _ready_ before wave 1. If
a step would race the server it talks to, have that step wait for the port;
ciabatta can't, because "ready" is a different question for every server.

**When the run ends, a background task is stopped.** It existed to get this run
through; leaving it up would hand you a process still holding its port for the
next run to collide with. To keep a dev server after a run, make it an ordinary
step (Ctrl-C ends the run), or start it with `ciabatta watch <command>`, which
the daemon owns and which outlives the terminal.

A background task runs inside the run, beside the graph, so **its output is its
node's log** — in the terminal, the TUI and the run's page — exactly as any other
step's is. (Before 0.8.2 it was handed to the daemon as a watch session, and its
node said only where to look.)

The `persistent:` step key was removed in 0.9.0, because background tasks do the
job and are better scoped. A config that still sets `persistent: true` is refused
with these directions rather than hanging on a step that used to be stepped over.

### After actions

Some things belong at the end of a run whichever way it went: dropping the test
database, collecting the reports, posting to the team channel. They go in the
workflow's `after:` array, named the way `needs` and `background` name things:

```yaml
# packages/web/.ciabatta/workflows/test.yaml
background:
  - db:serve # running while the tests run
after:
  - db:teardown # runs when the tests pass, and when they don't

steps:
  - name: integration
    run: yarn test:integration
```

An after action starts once every other step has finished — succeeded,
failed, or never got going because something upstream broke — so unlike a
`needs` dependent, a failure never leaves it blocked. It sees
`CIABATTA_RUN_OUTCOME`, `succeeded` or `failed`, so one that only matters when
something broke can say so on its step:

```yaml
# packages/db/.ciabatta/workflows/teardown.yaml
steps:
  - name: drop
    run: dropdb test
  - name: page-someone
    when: env.CIABATTA_RUN_OUTCOME == failed
    run: ./notify.sh "the web tests failed"
    needs: [drop]
```

- The run still fails for the step that broke; an after action's own failure
  fails a run that had otherwise passed.
- Its steps keep the order they declare among themselves, but the workflow may
  not declare `needs` of its own — it runs once everything is over, so there is
  nowhere for them to run.
- It is never cached: a clean-up skipped because "nothing changed" would not
  have cleaned.
- A run that is **stopped** skips them: stopping means start nothing further.
- The graph draws them in the last waves, marked `↪ after`.

### Re-running from where it failed

A run that fails in its last step has usually done a lot of work that is still
good. `--from-failed` carries on from there: the steps that passed aren't run
again, and the failed step and everything behind it are.

```console
$ ciabatta build
[build]   ✗ step test failed
To run again from the failure, without repeating what passed, add --from-failed.

$ ciabatta build --from-failed
[build]   ✓ carried step: compile (passed in the last run; not run again)
[build]   ▶ test
```

On the web app, a run that failed or was stopped has a **Re-run from failed**
button, which carries on from that run in particular.

- The graph is compiled fresh, so fixing the workflow file works: a step whose
  command changed runs again, and so does whatever follows it.
- Background tasks start again and after actions run again, because this run needs
  them too. A step a condition skipped asks its condition again.
- It can't see a change on disk that an earlier step would have reacted to. When
  those steps need repeating, run the workflow normally.

### Finding things

```console
$ ciabatta list -s proto
▪ proto  (packages/proto)
  Shared protobuf definitions
  owner: Grace

    generate         Generate language bindings from the .proto files
    owner: Grace     run with: ciabatta generate --only proto
```

`-s/--search` matches names, descriptions, owners, tags, and the commands steps
actually run. `-v` drills into the steps. The same data is on the daemon's HTTP
API (`GET /api/workspace`, `GET /api/workspace/graph?workflow=build`) for the
web app.

## Configuration

Ciabatta reads `.ciabatta/ciabatta.yaml`. Registries describe _where_ things go;
a workflow step with `kind: push` says _what_ to publish and _how_.

The fastest way to start is `ciabatta configure` (add a registry interactively)
or `ciabatta configure auto` (let Ciabatta inspect the repo and suggest
publishing workflows). You can also edit the file by hand:

```yaml
system:
  ci: github # gitlab | github | jenkins | circleci | azure | bitbucket
  containers:
    docker # docker | podman — when omitted, Ciabatta auto-detects
    # what is installed (prefers podman, then docker; asks
    # you to choose if both are present).

registries:
  nexus:
    # url and login_script expand environment variables with bash-style
    # defaults, so one config can target different environments.
    type: nexus
    url: "https://${NEXUS_HOST:-nexus.example.com}" # bare Nexus host
    repository: raw-hosted # which repo artifacts publish into
    format: raw # raw | npm | pypi
    tls_verify: true
    needs_auth: true

  s3:
    type: s3
    url: s3://my-artifacts-bucket # the bucket, with the s3:// scheme

workflows:
  release:
    description: Build the frontend and publish it
    steps:
      - name: build
        run: npm run build

      # Copy a local artifact to a templated publish path.
      - name: publish
        kind: push
        needs: [build]
        registry: nexus
        artifact: frontend/dist
        publish_path: "frontend/{CIABATTA_BRANCH}/{CIABATTA_COMMIT}/frontend"

  fetch:
    description: Pull the published bundle back down
    steps:
      # The same artifact, the other way. `from` names the push it mirrors, so
      # the registry and path are stated once.
      - name: fetch
        kind: pull
        from: release:publish
```

Workflows usually live one-file-each in `.ciabatta/workflows/<name>.yaml` — the
filename is the workflow name. Writing them inline under `workflows:` as above
suits a small project; a monorepo package gets a file.

A few rules worth knowing:

- If a `publish_path` references a variable that isn't set, Ciabatta **errors
  immediately** rather than publishing to a half-resolved path.
- Step commands and login scripts all receive every resolved `CIABATTA_*`
  variable (plus anything you pass with `-e`) in their environment.

Run `ciabatta config reference` for the full, always-up-to-date field listing.

### Nexus repositories: raw, npm, and PyPI

A Nexus registry picks its target repository and publish mechanism with three
fields:

- `repository` — the Nexus repo name (e.g. `raw-hosted`, `npm-hosted`). When set,
  `url` is the bare Nexus host and `/repository/<repository>` is appended for you.
  When omitted, `url` is used as the full repository URL (backwards compatible).
- `format` — `raw` (default), `npm`, or `pypi`, selecting how a push and a pull happen.
- `base_path` — _raw only_: an optional prefix prepended to every step's
  `publish_path`, so raw artifacts land under a common folder.

| `format` | How a push works                               | How a pull works                       | Requirements                              |
| -------- | ---------------------------------------------- | -------------------------------------- | ----------------------------------------- |
| `raw`    | HTTP `PUT`                                     | HTTP `GET`, file by file for a folder  | none                                      |
| `npm`    | `npm publish <artifact> --registry <repo>`     | `npm pack <package> --registry <repo>` | `npm` on `PATH`                           |
| `pypi`   | `twine upload --repository-url <repo> <files>` | `pip download <package> --no-deps`     | `twine` to push, `pip` to pull, on `PATH` |

For `npm` / `pypi`, a push step's `artifact` is the package tarball or the
`dist/` directory to publish, and `publish_path` is not used (the package name and
version determine where it lands). Both read credentials from
`CIABATTA_<NAME>_USER` / `_PASS`; npm also accepts a `CIABATTA_<NAME>_TOKEN`
bearer token.

A pull has no package to read that from, so it names one in `publish_path`:
`"@acme/sdk@1.2.3"`, or `"my-package@1.2.3"` for PyPI (`{VAR}` substitution works,
and a name with no version takes the newest). `artifact` is the folder the package
lands in, or a `.tgz` file name for npm. It is downloaded, not installed, and its
dependencies aren't fetched. In a raw repository `publish_path` can be a file or a
folder: a directory pushed one file at a time comes back the same way.

**Several artifacts from one pull node.** In place of `publish_path` and
`artifact`, a pull can list `artifacts:`, each entry with its own
`publish_path` (what to fetch, as above) and `artifact` (where it lands;
defaults to the step's directory). It logs in once, downloads them side by
side, and fails if any of them does, so a step that `needs` it can count on
all of them. Each entry goes through the pull cache on its own, so
`--fetch-only`, `--prefetch` and working offline treat it like a node of its
own. A pull by branch probes the first entry that names `{CIABATTA_COMMIT}`
and uses that commit for all of them; with `from:`, only the registry comes
from the push. Setting both the list and `publish_path`/`artifact` is refused,
and it isn't for pushes (use a glob list) or Docker/ECR images.

```yaml
- name: vendor
  kind: pull
  registry: nexus
  artifacts:
    - publish_path: "shared/proto/{CIABATTA_BRANCH}/{CIABATTA_COMMIT}/proto"
      artifact: vendor/proto
    - publish_path: "tools/protoc-gen/{PROTOC_GEN_VERSION}/protoc-gen"
      artifact: bin/protoc-gen
```

On an `npm` or `pypi` registry the entries are package specs instead
(`"@acme/sdk@1.2.3"`), one list per registry.

```yaml
# Publish an npm package straight to a Nexus npm repository.
registries:
  sdk:
    type: nexus
    url: https://nexus.example.com
    repository: npm-hosted
    format: npm

workflows:
  release:
    steps:
      - name: publish
        kind: push
        registry: sdk
        artifact: packages/sdk # tarball or package directory

  fetch-sdk:
    steps:
      - name: fetch
        kind: pull
        registry: sdk
        publish_path: "@acme/sdk@1.2.3" # which package
        artifact: vendor # where it lands
```

### Pulling off the network: the pull cache, `--fetch-only` and `--prefetch`

Every `kind: pull` from Nexus (raw, npm or PyPI), Artifactory, S3 or a generic
endpoint goes through a pull cache on this machine,
`~/.ciabatta/cache/pulls/` (or under `CIABATTA_CACHE_DIR`). The pull downloads
into it and is copied into the working tree from there, so the cache always
holds the newest copy fetched. When the registry can't be reached (off the VPN,
on a plane, the login failing), the pull is served from that copy and the
step's log says so:

```text
warning: couldn't pull from 'nexus' (HTTP GET from https://nexus.example.com/… failed).
Using ONLY the cached copy of https://nexus.example.com/…, fetched 2026-11-10T09:12:44Z — it may be out of date
```

With nothing cached, the pull fails the way it always did. A pull by branch
(`{CIABATTA_COMMIT}` in `publish_path`) that can't reach the registry uses the
newest commit on the branch that the cache has a copy of.

The graph says which steps pull from a registry, and two flags use that:

```bash
ciabatta build --fetch-only   # run only the registry pulls, into the cache; nothing else
ciabatta build --prefetch     # add a `prefetch` node that fetches them all first, then build
```

`--fetch-only` runs only the graph's registry pulls, and only into the cache: no
build step runs, nothing is pushed, and the working tree isn't touched. It's
for filling the cache before going off the network, so a pull it can't reach
fails it.

`--prefetch` runs the whole workflow with a node called `prefetch` at the
front: it fetches every registry pull into the cache, and every step that
needed nothing now needs it, so a registry that's down shows up in the first
second rather than at the last pull. The pull steps then copy what it fetched
instead of downloading again. Off the network, a pull the cache already has is
kept at that copy (with the warning above) rather than failing the node. The
node fetches only what's left after `--filter`/`--only`, is never cached, and
doesn't make anything behind it rebuild. Background tasks and `after:` actions
don't wait for it. `--graph` shows it.

To make it the default, set it in the root config, and turn it off for one run
with `--no-prefetch`:

```yaml
workspace:
  prefetch: true
```

`ciabatta cache clean --pulls` empties the pull cache — every project's, since
it's shared — and leaves this project's build cache alone.

A pull step that brings its own `run:`/`script:` is left out of both, since
ciabatta can't know what that command fetches. Docker and ECR pulls aren't
cached here: the container engine already keeps the image once it's been
pulled.

### S3

An S3 registry drives the AWS CLI, so it's just a bucket URL: set `url` to
`s3://<bucket>` and a push step's `publish_path` becomes the object key.

```yaml
registries:
  s3:
    type: s3 # inferred when the name contains "s3"
    url: s3://my-artifacts-bucket

workflows:
  release:
    steps:
      - name: publish
        kind: push
        registry: s3
        artifact: target/release/app
        publish_path: "app/{CIABATTA_BRANCH}/{CIABATTA_COMMIT}/app"
        # uploads to s3://my-artifacts-bucket/app/<branch>/<commit>/app
```

- **Auth** uses the standard AWS credential chain — `AWS_ACCESS_KEY_ID` /
  `AWS_SECRET_ACCESS_KEY`, `AWS_PROFILE`, or an instance/role profile — so no
  `login_script` is needed. Set `AWS_REGION` if your bucket isn't in the CLI's
  default region.
- The `aws` CLI must be installed and configured on the machine or CI runner;
  Ciabatta shells out to `aws s3 cp` for both push and pull.

### Docker / ECR images

For `docker`- and `ecr`-type registries, point a push step at a **locally-built
image** with `local_image`. Ciabatta retags it to the registry's target
reference and pushes it — so you don't have to bake the registry URL into your
`docker build`:

```yaml
registries:
  myecr:
    type: ecr # inferred when the name contains "ecr"
    url: 123456789.dkr.ecr.us-east-1.amazonaws.com

workflows:
  release:
    steps:
      # Build the image locally; ciabatta handles the tag + push.
      - name: image
        run: docker build -t app:latest .

      - name: publish
        kind: push
        needs: [image]
        registry: myecr
        local_image: app:latest # a local image (name or name:tag)
        publish_path: "app:{CIABATTA_COMMIT}" # remote image ref (repo[:tag])
```

On push this runs `docker tag app:latest <url>/app:<commit>` then
`docker push <url>/app:<commit>`. On pull it pulls that remote reference and
retags it back to `app:latest`. Omit `publish_path` to reuse `local_image`
verbatim as the remote reference. ECR auto-logs in via
`aws ecr get-login-password`; plain Docker registries use
`CIABATTA_<REGISTRY>_USER` / `_PASS`.

## Ordering: edges, not stages

Publishing used to run through a fixed `login → pre → main → post` pipeline with
per-direction overrides. It doesn't any more — what those stages were for is
what a graph already does, and each piece is now a node you can see on the
graph, filter, cache and fail independently.

| Was                | Is now                               |
| ------------------ | ------------------------------------ |
| a `pre` command    | a step, and a `needs` edge to it     |
| a `post` command   | a step that `needs` the transfer     |
| a `login` override | the registry's own `login_script`    |
| a `main` override  | a `run:` on the transfer step itself |

```yaml
steps:
  - name: bundle
    run: python scripts/bundle.py

  - name: publish
    kind: push
    needs: [bundle]
    registry: nexus
    artifact: frontend/dist
    publish_path: "front/{CIABATTA_COMMIT}/dist"

  - name: notify
    run: ./scripts/notify.sh deployed
    needs: [publish]
```

## Runs

Everything ciabatta runs is a workflow: a **DAG of dependent steps** — build →
migrate → release, and so on. A workflow lives in its own file, one per name,
so a complex pipeline doesn't clutter `ciabatta.yaml`:

```yaml
# packages/web/.ciabatta/workflows/deploy.yaml — the filename is the name.
description: Migrate and release the web app
required_env: [RUN_TOKEN, AWS_REGION] # gate the whole graph

steps:
  - name: build
    script: scripts/build.sh # a bash file… (or use `run:` inline)

  - name: migrate
    script: scripts/migrate.sh
    needs: [build] # runs once "build" succeeds (a DAG edge)
    on_error: fix_migrate # on failure, jump to a recovery node

  - name: fix_migrate # a recovery node: a choice of fixes
    recover: true
    message: "Migration failed — choose how to recover:"
    retry: migrate # re-run this step after a fix succeeds
    options:
      - label: Roll back
        script: scripts/rollback.sh
      - label: Force unlock
        run: make unlock
        default: true

  - name: release
    script: scripts/release.sh
    needs: [migrate]
```

Steps whose `needs` are all satisfied **run in parallel** — every one that can
start does, up to `--jobs` (default: `CIABATTA_JOBS`, then the CPU count), and
the next starts as soon as one finishes. `-j 1` runs them one at a time.
Against the CPU count, only steps that are working count: one that has used next
to no CPU for three seconds, such as a dev server that is up, makes room for
another, so a run can have more servers than the machine has cores. A step that
only waits for work done elsewhere (a `docker build`, a deploy) makes room too.
A limit you set with `--jobs` or `CIABATTA_JOBS` counts every running step. The
graph is validated up front (missing edges, non-recovery `on_error` targets, and
cycles are rejected before anything runs).

**Custom arguments.** Everything after a bare `...` belongs to the workflow, not
to ciabatta, and each becomes an environment variable for the steps, its name
upper-cased with `-` and `.` turned into `_`:

```bash
ciabatta deploy --force ... --target=arm64 --region eu --verbose
#   TARGET=arm64  REGION=eu  VERBOSE=true
```

An argument is just a variable set from the terminal, so it counts toward
`required_env`. Arguments come first: one beats the same name set in the shell,
by `-e`, or in any `.env` file, and the environment summary says so
(`precedence: arguments after ... > terminal > …`, and `overrides the terminal`
beside an argument that replaced a shell value).

They're listed apart, in yellow, in the environment summary before the run, in
the TUI log, and on the run's page — with a nudge to move them into an env
profile if the run needs them every time.

**`required_env`** lists variables the workflow needs. Before anything runs,
each is checked; if one is empty or unset the run is aborted and no step runs.
The terminal says so in yellow, naming each missing variable and every way to
set it with the names filled in — `ciabatta deploy ... --api-token=…`,
`-e API_TOKEN=…`, a line in the right `.env`, or `export` — and the `--gui` view
shows the same.

Started from the **web app**, a missing variable isn't a failure — the launcher
refuses to start the run and asks you for the values instead, then starts it with
what you typed. Ciabatta checks the daemon's own environment and any `env_file`
the workflow sources first, so it only prompts for what genuinely has nowhere
else to come from.

### The environment is printed before anything runs

A workflow's steps are shell scripts, and the difference between "works here"
and "fails there" is far more often a variable than the graph. So every run
prints the variables it depends on first — the same way it prints the graph
before executing it:

```
Environment for 'web' — 5 variable(s) this run depends on
  sourcing .env
  API_TOKEN     ••••••••                  [environment · required_env · used by deploy]
  AWS_REGION    eu-west-1                 [env file · .env · required_env · used by deploy]
  STAGE         prod                      [environment · required_env · used by build, deploy]
  DATABASE_URL  postgres://localhost/app  [env file · .env]
  JOBS          4                         [config · used by build]
```

The list is everything the run is actually wired to: `required_env`, every key
in the `.env` files it sources, the `[env]` tables that cascade from
sub-workspace to workflow to step, and every `$VAR` the step commands, working
directories and `when` / `skip_if` conditions read. Each line says where the
value came from (`environment` — your shell, CI, or `-e` — beats `env file`,
which beats `config`) and which steps depend on it. Anything unset is shown as
such, and required variables that are missing are called out before the run
aborts on them.

**Values whose names look like secrets** (`*_TOKEN`, `*_SECRET*`, `*PASSWORD*`,
`*_KEY`, `*_PASS`, `*AUTH*`, …) are masked. This output goes into CI logs.

The same list is served to the web app, where each variable is drawn as a node
feeding into the steps that read it — click one to light up its dependents. The
TUI's `.env` tab (`e`) shows it in the same colours.

**To see it without running anything**, `ciabatta env show` resolves the
environment exactly as a run about to start would, prints the report, and
stops. It takes the flags a run takes that change the environment — `-e`,
`--env-profile`, `--local`, `--release`, `--only`, `--filter`, and arguments
after `...` — so it answers "what would this command see?":

```bash
ciabatta env show build                          # what `ciabatta build` would see
ciabatta env show build -e STAGE=prod --env-profile staging
ciabatta env show deploy ... --target=arm64      # custom arguments count too
ciabatta env show                                # the .env search from here, no workflow
ciabatta env show build --json                   # the same report, as JSON
```

Nothing is copied for `--env-profile`: the profile's values are read where they
are. Secret-looking values are masked here too.

### Build variables are auto-sourced

Every `ciabatta run` **auto-sources the `CIABATTA_*` build variables from your
local git** (`CIABATTA_BRANCH` / `_COMMIT` / `_TAG` / `_BUILD_NUMBER`, plus the
derived `CIABATTA_PATH`) and makes them available to every step, `run` command,
and phase hook — the same set `ciabatta source` prints, so you don't need to
`eval "$(ciabatta source)"` first. This happens regardless of `--local` /
`CIABATTA_ENV`, so a run's script can reference `$CIABATTA_COMMIT` on a plain
dev-machine run:

```yaml
steps:
  - name: release
    run: ./scripts/release.sh --tag $CIABATTA_COMMIT
```

Only _unset_ variables are filled in: anything you provide explicitly — from a CI
system, the ambient environment, or `-e CIABATTA_BRANCH=…` — takes precedence. A
non-git directory is fine; the run just proceeds without the git-derived values.

### Error recovery ("if error")

When a step with `on_error` fails, control jumps to its **recovery node**, which
presents a list of fix `options`:

- With **`--gui`**, the browser shows fix-it buttons — click one to run that fix.
- Without a UI (plain / CI), the option marked **`default = true`** runs
  automatically (unattended self-heal); if none is marked, the run fails and
  prints the available remedies.
- After a fix succeeds, **`retry`** re-runs the named step. Retry loops are
  bounded so a persistently failing step can't spin forever.

### Asking for a value mid-run

A step can stop and ask whoever is watching the run:

```bash
region=$(ciabatta input "Which region?" --details "Where the stack is created." \
  --default us-east-1 --env DEPLOY_REGION)
ciabatta input "Flip the maintenance switch, then continue" --enter
```

- In a **terminal**, the prompt appears under the run with a live countdown;
  other steps' output waits until you answer. Ctrl-C stops the run.
- With **`--gui`** (or a run started in the web app), a banner appears at the
  top of every page of the app, and the page stays usable behind it. Click it to
  answer. It comes back after a reload, until the question is answered, times out,
  or the run stops. `--enter` shows a single Continue button.
- With **`--tui`**, the same banner sits above the steps: press `a` or click it to
  answer, and Esc to come back to it later.
- With **nobody** to ask (CI, piped), the question takes its `--default`, or fails
  the step and names the variable to set.

#### Passwords for `sudo`, `ssh` and `git`

A step has no terminal, so a tool that reads a password from one used to fail
with "a terminal is required". On Linux and macOS each run now writes a small
password helper and points `SUDO_ASKPASS`, `SSH_ASKPASS` and `GIT_ASKPASS` at
it, so the prompt is asked through the run like `ciabatta input --secret`: in
the terminal, the TUI's banner, or the web app's dialog. A `sudo` wrapper sits
first on the step's `PATH` and adds `-A`, so `sudo apt install …` works without
being rewritten. It leaves `sudo -S`, `-n` and `-A` alone, and a variable you've
already set keeps its value.

With nobody to ask (CI), the prompt fails the step as before. Passwordless
`sudo` never asks. Each `sudo` in a run may ask again, because without a
terminal `sudo` has nowhere to remember the password.

`--env VAR` answers from `VAR` without asking whenever it's set. `--secret`
masks the answer. How long a question waits is unlimited unless the root
config says otherwise, or `--timeout` overrides it:

```yaml
workspace:
  input_timeout: 5m # 0 / "none" waits forever (the default)
  max_concurrent_runs: 2 # runs of this workspace at once here (default 1; 0 = no limit)
```

`max_concurrent_runs` counts every run of the workspace on the machine — the
terminal, the daemon, a second terminal — and is **1 unless set**. A run past
the limit waits for a slot before its first step, says so, and starts as soon
as one frees up, naming the run that holds the slot. A run started by a step
of another run shares its slot. `--start-anyway` starts a run now regardless,
without taking a slot. If a run waits on a slot that nothing should
be holding, `ciabatta self reset` stops the daemon and every run holding a
slot, and clears `~/.ciabatta/run-slots`.

### Watching and building runs in the browser

```bash
ciabatta deploy --gui         # live view: graph + streaming logs + fix buttons
```

`--gui` hands the run to the daemon and opens a page at
`http://oven.localhost/run/<id>` showing each step lighting up as it runs,
per-step logs, and interactive recovery. The daemon owns the run, so it keeps
going if you close the terminal.

**Edit graph** on a run's page switches its graph into edit mode. Click a step
to remove it (whatever needed it then needs what it needed), take away
something it needs, or add a dependency from a searchable list. That can be
another step of its workflow, or another sub-workspace's workflow, which the
whole workflow then waits for (its `needs:`). Nothing is written until
**Save**. Save writes each workflow file exactly as shown, touching only the
lines that change and keeping comments. It checks every file reads back as
shown, and if one doesn't, none are written. Workflows written inside a
`ciabatta.yaml` rather than in `.ciabatta/workflows/<name>.yaml`, TOML
workflows, and `[workspace] depends_on` are shown but can't be edited there.

## Caching

Off until a workspace opts in. A cache that turns itself on is a cache that will
one day serve somebody a stale artifact they never asked it to keep.

```bash
ciabatta cache init build      # propose inputs and outputs for the `build` workflow
ciabatta dry-run build         # what would be reused, and why not
ciabatta dry-run build --diff  # ...with the lines that changed
ciabatta cache status          # what the local store is holding
```

**The local store lives outside the checkout**, in
`~/.ciabatta/cache/projects/<repo>-<hash>/` — one directory per checkout,
named after where it is on disk — so `git clean -xdf` clears the build output
without throwing every cached build away with it. Set `CIABATTA_CACHE_DIR` to
put it somewhere else (a CI runner's cache volume, a bigger disk). A store left
in `.ciabatta/cache/` by an older version is moved there the first time it's
used. `ciabatta cache clean` still clears this project's entries, and only
this project's; `ciabatta cache clean --pulls` clears the machine-wide pull
cache instead.

**Cache settings live with the workflow they describe** — in
`.ciabatta/workflows/<name>.yaml`, next to the steps — because what a build
reads is a property of that build. A `build` and a `test` in the same package
read different files and produce different things, and one section per config
gave them no way to say so.

```yaml
# packages/api/.ciabatta/workflows/build.yaml
cache:
  enabled: true
  # Paths are relative to the WORKSPACE ROOT, not to this file — note the
  # `packages/api/` on each one. See below for why.
  inputs: [
      "packages/api/src/**/*", # what the build READS
      "packages/api/Cargo.toml",
    ]
  outputs: ["packages/api/target/release/app"] # what the build WRITES
  exclude:
    [packages/api/target] # never counted as an input (outputs
    # never are; this keeps the rest of
    # target/ out of the key too)
  env:
    [PROFILE] # OPTIONAL: extra variables to key on.
    # Every `env:` and `required_env`
    # variable already keys the cache.

steps:
  - name: compile
    run: cargo build --release
```

**Every path is relative to the workspace root**, wherever the `cache:` section
is written. One project is one cache — one store, one entry namespace, and one
`cache.remote`, which is read from the root — so one directory has to be what
those paths mean. Resolving them against each package instead would leave any
step reaching a sibling to spell it `../`, and a `../` in a stored path walks
back out of the cache entry it belongs to: every entry for that target ends up
writing its output to the same shared location, and restoring one hands back
another's file. `ciabatta why <step>` lists what a section actually matched,
which is the fastest way to check you got the prefix right.

`ciabatta cache init` writes the prefix for you — run it in the package and it
proposes paths already rooted correctly.

Patterns are globs, and `**` means "at any depth" however you write it:
`src/**/*.rs`, `src/**.rs` and `**.json` all work — `**.json` is every `.json`
file below the workspace root.

A step can narrow it further with its own `cache:`, layered over the workflow's
field by field — so a step that declares only `env:` keeps the workflow's inputs
and outputs, and does not silently turn caching off by failing to mention
`enabled`.

`ciabatta cache init` writes into the workflow file. With one workflow in the
package the name is optional; with several you name the one you mean, because
guessing would write the wrong answer into the wrong file.

A stage has exactly **three** dependencies, and any of them changing is a
rebuild:

1. its **input files**,
2. its **environment variables** — every name in its workflow's `env` and
   `required_env` lists, plus anything extra listed in `cache.env`,
3. the **outputs of the stages it needs**.

**Variables key the cache without being repeated.** A workflow declares its
variables in two places, and both are part of every step's key:

```yaml
# packages/api/.ciabatta/workflows/build.yaml
env: [MODE] # used by its steps, by name — the value is the .env's
required_env: [API_URL, DEPLOY_TOKEN] # must be set, or the run won't start
```

A workflow's `env` is a list of names, never values: which value `MODE` has is
decided by the `.env` the run sources — and so by the env profile elected for
it — or by the terminal. Unlike `required_env`, a name in `env` may be unset.
(Before 0.6.4 it was a map of values; that shape is now refused with the list
it should be.)

Change `MODE`, or run with a different `API_URL`, and the steps rebuild.
`required_env` values go into the key (and the stored manifest, which is
shared through the remote cache) as a SHA-256 digest, because that is where
tokens get declared: a new token still invalidates the entry, but the token
itself is never written down. `cache.env` is only for a variable a build reads
from the ambient environment without declaring it. (`REQUIRED_ENV`, the
spelling before 0.6.0, still works.)

The run page shows both lists — `required_env` first, then `env`, then the
variables a step's `when`/`skip_if` conditions test — and marks every variable
that is part of a cache key. Commands and scripts aren't scanned for `$VAR`:
a variable a build depends on belongs in `env` or `required_env`.

The third is what makes a _graph_ cacheable rather than just a directory. Change
a `.proto` file and `proto:generate` misses; its outputs change; every stage
downstream of it misses too — each for a reason it can name.

That propagation runs on output hashes, so it needs outputs to hash. A stage
that declares none — an uncached one, or one that lists `inputs:` and stops —
runs every time and looks identical afterwards no matter what it just did, so a
downstream key agreeing proves nothing. **Anything behind such a stage runs
too**, and says why:

```
● build   rebuild — generate ran and declares no `cache.outputs`, so there's no
                    telling whether what this step consumes changed
```

The same holds for a stage that failed and was recovered around: what it left
behind is unrecorded, so nothing downstream is served from the cache. Declaring
`cache.outputs` on the stage is what buys the reuse back — then an unchanged
output set stops the invalidation there, and only what genuinely moved rebuilds.

Two things worth being explicit about:

**An output is never an input.** Any file an `outputs` pattern covers is left
out of the key even when `inputs` matches it — otherwise a build would change
its own key by writing its output, and never be reused. The patterns decide, not
the files on disk, so the key is the same before the first build as after it.
The overlap is still a config worth fixing, so the run log, `dry-run`, `why` and
the run page name the files (`3 file(s) match both cache.inputs and
cache.outputs …`). A step whose every input is also an output isn't cached at
all: an empty key would hit forever.

**An undeclared input is a wrong answer, not a slow one.** If a build reads a
file that isn't in `inputs`, changing that file won't change the key and the
cache will confidently hand back the wrong artifact. That's why `cache init`
scaffolds `inputs` from the directory's real contents instead of leaving it
empty, and why `dry-run` exists.

**Outputs are verified, not assumed.** A key match says the inputs didn't
change; it says nothing about whether somebody deleted `dist/` or hand-edited a
generated file. So the outputs are hashed too, and a mismatch is a restore or a
rebuild — the difference between "we think this is current" and "this is
current".

`ciabatta dry-run` is the command that makes the cache trustworthy. For every
stage it prints the decision, and when the answer is "rebuild" it shows the diff
that explains it — the changed files with their lines, the environment variables
that moved, and the upstream stages that produced something different. The same
view is on the **Cache** page of the web app, and on each node of the workflow
graph.

**Steps that write nothing.** A step with no `outputs` — a lint, a test — can't
be accounted for, so it reruns every time and forces every step that needs it to
rebuild too. If it genuinely writes nothing a later step reads, say so:

```yaml
cache:
  enabled: true
  inputs: ["packages/api/src/**/*"]
  no_outputs: true # skipped on unchanged inputs; holds nothing back
```

**Comments that don't rebuild.** Put this at the top of the **root**
`ciabatta.yaml`, beside `cache:` rather than inside it, and editing a comment or
a blank line no longer changes a cache key:

```yaml
sha_without_comments: true
```

It covers Rust, Python, JavaScript and TypeScript (JSX included). Every other
file, any source file that doesn't parse, and any over 1 MB is hashed as it is. Strings are
never touched, and comments that something reads still count: Rust doc comments
(`///`, `//!`), Python docstrings, `# type:`, `# noqa`, and JavaScript comments
holding an `@`, `eslint`, `webpack` and the like. Turning it on changes the key of
every file with comments, so expect one rebuild.

A reused build is the one from before the comment moved, so line numbers in its
panics and stack traces, and any comments it copied into its output, are the old
ones. A step that is *about* comments or layout, such as a formatter's check or a
documentation build, should opt out, or it will be skipped when it had something
to say:

```yaml
cache:
  sha_without_comments: false # in the workflow or the step
```

**What a run rebuilt.** When a run in the terminal or the TUI ends, it lists in
green each step that ran because the cache couldn't answer for it, and why.

**Rust builds: let Cargo name the files.** Hand-listing every crate, manifest
and `target/` artifact in a multi-crate workspace goes stale the day someone
adds a path dependency. `cache.cargo` asks `cargo metadata --no-deps --offline`
instead:

```yaml
cache:
  enabled: true
  gitignore: true # leave whatever git ignores out of the inputs
  cargo:
    package: api # omit for what `cargo build` would build here; `workspace: true` for all
    profile: release # debug (the default) | release | ${CARGO_PROFILE:-release}
    artifacts: [bin] # bin | lib | cdylib | dylib | staticlib
```

`profile` is `debug` or `release` — the `target/` directory the artifacts land
in. To choose it per run, name an environment variable instead: `$CARGO_PROFILE`,
`${CARGO_PROFILE}`, or `${CARGO_PROFILE:-release}` for a default when it's unset
(otherwise `debug`). Its value comes from the step's `.env`, the elected env
profile, or the shell (`CARGO_PROFILE=release ciabatta build`), anything other
than `debug` or `release` is an error, and the variable keys the cache — a
release build is never handed a debug build's binary. Have the step build the
same way, with the same default:

```yaml
run: cargo build -p api $([ "${CARGO_PROFILE:-release}" = release ] && echo --release)
```

Inputs become every package directory in the path-dependency closure (git-ignored
files left out), every crate a `[patch]`/`[replace]` entry points at by path, any
target source outside its package (`[[bin]] path = "../shared/main.rs"`), plus
the workspace `Cargo.toml`, `Cargo.lock`, and any `rust-toolchain` or
`.cargo/config`; outputs become the selected packages' artifacts under the target
directory Cargo reports — under `target/<triple>/` when the build is for one, whether
that comes from `target:`, `CARGO_BUILD_TARGET` or `build.target` in
`.cargo/config.toml`. The key also covers `rustc -vV` (so another compiler or
another OS never reuses an artifact) and `RUSTFLAGS`, `CARGO_ENCODED_RUSTFLAGS`,
`CARGO_BUILD_RUSTFLAGS` and `CARGO_BUILD_TARGET`, declared or not.

**Building the whole workspace.** Leaving `package` out selects what a bare
`cargo build` would: in a virtual workspace, its `default-members`, or every
member when there are none; in a root `Cargo.toml` that is also a package, just
that package. When the step runs `cargo build --workspace`, say so, or the
members outside that set are neither keyed on nor stored:

```yaml
cache:
  enabled: true
  cargo:
    workspace: true # every member, as --workspace
    exclude: [xtask] # optional, as --exclude
    profile: release
    artifacts: [bin]
steps:
  - name: compile
    run: cargo build --workspace --exclude xtask --release
```

`workspace: true` can't be combined with `package`/`packages`, and `exclude`
needs it. An excluded member that a selected one depends on is still an input,
just not an output.

What Cargo can't say is reported once a build has shown it, with the fix: a file
read from outside the crates (`include_str!("../../schemas/api.json")`) → add it
to `cache.inputs` (`"schemas/**"` works); a variable a build script reruns on
(`cargo:rerun-if-env-changed=PAGE_SIZE`) → list it in the workflow's `env:`. To
share builds through the remote cache, pin the toolchain with
`rust-toolchain.toml`: entries are shared only between identical compilers on
the same host. Each step reads its own
sub-workspace's `Cargo.toml` by default, so several Cargo workspaces in one repo
each get their own lockfile, and a path dependency living in another ciabatta
sub-workspace is keyed on rather than excluded. After a build, the dep-info files
rustc writes are checked against the inputs, and anything it read that they
don't cover is reported by the run, `dry-run` and `why`. `cache init` writes this
section for a directory Cargo can read. The in-app docs (**Docs → Rust builds**)
go through every case.

**Why didn't it hit?** A reused step shows a cache icon on the run page's
graph; click it for the entry it used. _Inspect cache_, in a run's header,
shows what the cache decided for every step — reused, missed and why, or blocked
by an upstream step — with what to change for each.

In inspect mode every node also shows the start of its **cache key**, and
clicking a step lists **every file behind that key with its SHA-256** — the
inputs the key was computed from and the outputs that were stored (or, while
the step is still building, the outputs on disk right now). The hashes are the
ones `sha256sum` prints, and the copy button gives the list in the format
`sha256sum -c` checks, so "is the cache seeing the file I think it is?" is a
question you can answer by hand.

### Proving the inputs are right: `--authoritative`

`dry-run` shows you what the cache _thinks_. `--authoritative` checks whether it
is entitled to think it.

```bash
ciabatta build --authoritative
```

Every step runs in its own directory containing the files it declared under
`cache.inputs`, the declared outputs of the steps it `needs`, and nothing else,
laid out the way the project root is — so a
path that reaches sideways (`../schemas/*.json`) or writes upward
(`../dist/thing.vsix`) still resolves. A step that reads something it never
declared doesn't find it and fails, right now, instead of being handed a stale
artifact six weeks later when the undeclared file has changed and nothing
noticed. Declared outputs are copied back afterwards, so the run leaves the same
artifacts in the same places as an ordinary one.

The cache is switched off for these runs. A cache hit skips a step, and a step
that doesn't run isn't held to anything — and the cache is the thing under
suspicion in the first place.

**It is opt-in and stays that way.** This is not Bazel and doesn't pretend to
be: there is no hermetic toolchain, and no attempt to isolate `$HOME`, the
network, or the clock. The compiler and the package manager are whatever the
machine has. It answers one question — _are my inputs complete?_

Some steps genuinely need state that is not a source file. `yarn run check` has
to sit inside its yarn project; a cargo build wants the shared `target/`.
Listing `node_modules` under `inputs` would put a hundred thousand derived files
in the cache key and call them sources, so name them separately instead:

```bash
ciabatta build --authoritative \
  --sandbox-also node_modules --sandbox-also .yarn \
  --sandbox-also package.json --sandbox-also yarn.lock --sandbox-also .yarnrc.yml
```

Those paths are symlinked rather than copied, and everything they cover is
explicitly outside what the run vouches for. That it's a flag rather than a
config field is deliberate: a weakened check you retype at the call site stays
visible in a way that one line added to a config file two years ago does not.

A failed step's sandbox is kept, at `.ciabatta/.cache/authoritative/<step>/`,
because what the step could see when it failed is the whole question. A step
that declares no `inputs` at all isn't isolated — an empty directory would fail
it for reasons unrelated to its declarations — and is listed at the end as
unverified.

## The remote cache

A small server anyone can stand up, so a team's builds stop repeating each
other's work. It keeps artifacts on its own filesystem in the same layout the
local cache uses — no object store to provision, no database to migrate.

```bash
# On the server
ciabatta remote-cache init
ciabatta remote-cache start

# On each developer's machine
ciabatta remote-cache login http://cache.example.com:8380
ciabatta cache init --remote http://cache.example.com:8380
```

A project is known to the server by its **name and an id the server assigns**.
The id is written back into the workspace config and committed.

The remote is the one piece of cache config that stays in `ciabatta.yaml`: it's
a single server for the whole project, and repeating it in every workflow file
would be four places to change when the server moves. So `cache init --remote`
needs no workflow named, and run from inside a package of a monorepo it still
writes to the root config — the only one whose `cache.remote` is read.

```yaml
# .ciabatta/ciabatta.yaml
cache:
  remote:
    url: http://cache.example.com:8380
    project: 7f3a-… # assigned on first contact — commit this
```

That id is what makes every checkout and every CI runner resolve to the same
project. Names get reused and renamed; two teams both calling their repo `api`
must never end up silently sharing a cache, and the id is what prevents it.

### The server's own page

The cache server serves an admin app at its root — open
`http://cache.example.com:8380/` in a browser — light or dark, following the
system or picked in its header. It charts the **hit rate** and **lookups per
day** (hits and misses, over the last 7, 30 or 90 days — the server keeps a
daily tally for a quarter), which projects and targets miss most, and for
reported builds, their outcomes and how many steps each reused. It also shows
when the cache was **last used and last saved to**, what's stored against the
size limit, every project with its targets ranked by misses, recent traffic,
and what retention will evict next. Those counts are kept per project and per
target, and survive restarts.

From them the server derives **insights** — the few things worth changing,
each phrased as the change: a target uploaded again and again but never reused
(its key isn't stable), one that keeps missing but nobody uploads (every client
is read-only, or it has no outputs), one that hits only a fraction of lookups
(machines key it differently), a cache nothing has written to in a week, a store
near its limit. `ciabatta remote-cache status` and the web app's Remote tab show
the same.

And it does the one thing the CLI does badly: **minting credentials**.

`ciabatta remote-cache add-user` prints a hash for you to paste into the config
and restart around, which is fine once and tiresome forever. The page writes the
user to the server's own list and hands back the token there and then. The token
is displayed exactly once — only its SHA-256 is kept — so if it's lost the
credential has to be reissued rather than recovered.

Two rules govern who may do that:

- On a **`token`** or **`ldap`** server, only an **admin** — a user with
  `admin: true`. Admin is granted in the operator's own config file, or by an
  existing admin.
- On an **`open`** server, anyone who can reach it. Open mode already means "I
  trust whoever is on this network", and refusing would leave no way to mint the
  first credential when locking the cache down. **But a user created on an open
  server is never an admin** — otherwise somebody could grant themselves lasting
  control while the door was open and keep it after it was shut.

So the migration from open to authenticated is: create the users you want on the
page, add one `admin: true` user to `auth.users` in the config, set
`auth.mode: token`, and restart. Server-managed users live in
`<storage>/users.json`; config-declared ones stay yours, and the page will
neither shadow nor delete them.

### Builds, kept on the server

Every run in a workspace with a `cache.remote` reports itself to the server
when it finishes: the workflow, how it ended and how long it took, who ran it
and where (and under which CI system), the branch, commit and tag, and **the
flow it ran** — every step with what it needed, its status and timing, and
what the cache made of it (reused from where, under which key, or why not).
Metadata only: logs never leave the machine that produced them.

The server's page has a **Builds** view — also at `/builds` — listing them
newest first across every project; click one to see its flow drawn as a graph
and its steps in a table. The latest 500 builds per project are kept, and a
project's go with it when it is forgotten.

### TLS

The server serves HTTPS itself when given a certificate and key:

```yaml
server:
  tls:
    cert: tls/cert.pem # relative to the config file
    key: tls/key.pem
```

`ciabatta remote-cache init --tls [--tls-host cache.internal]` generates a
self-signed pair and writes that section; the server prints the certificate's
SHA-256 fingerprint on start. Clients trust it without turning verification off:

```bash
ciabatta remote-cache login https://cache.internal:8380 --ca-cert cert.pem
export CIABATTA_REMOTE_CA=/path/to/cert.pem   # CI, without a login
```

Behind a reverse proxy that already terminates TLS, leave `server.tls` out. A
machine that can't be given the certificate can opt out of verification:

```yaml
cache:
  remote:
    url: https://cache.example.com
    tls_verify: false # defaults to true
```

`ciabatta remote-cache login --no-tls-verify` does the same for the login itself
and remembers it for later commands against that server.

Know what you're buying. With verification off, HTTPS is an encrypted channel to
whoever answered — so the build artifacts it hands back are only as trustworthy
as the network between you. Installing the CA certificate is the better fix
wherever it's available.

### Authentication

Authentication is `open`, `token`, or **LDAPS** against the directory you
already run:

```yaml
auth:
  mode: ldap
  ldap:
    url: ldaps://ldap.example.com:636
    bind_dn: "uid={username},ou=people,dc=example,dc=com"
    required_group: "cn=engineering,ou=groups,dc=example,dc=com"
    write_groups: ["cn=ci,ou=groups,dc=example,dc=com"] # others are read-only
    tls_verify: true
```

Read access is a convenience; **write access is trust** — whoever can write to a
cache decides what everyone else's build produces. That's why `read_only` exists
on both a token user and an LDAP group: a fork's CI should benefit from the
cache without being able to poison it.

Cached artifacts are pruned on a retention policy, aged from **last use** rather
than from creation — the artifact everyone still depends on shouldn't be evicted
for being old:

```yaml
retention:
  max_age: 30d
  max_size: 10GB
```

### Running one locally

Everything above works on one machine, which is the sanest way to try the remote
cache before pointing a team at it. Two things to know first:

**The cache server and the ciabatta daemon are different processes.** The daemon
serves the web app on **80** (or 8099); the remote cache is its own server on **8380**.
They don't know about each other and don't share a port, so running both is just
picking two free ones.

**`remote-cache start` runs in the foreground.** It's a server — it holds the
terminal until you stop it. Use a second terminal, or background it.

```bash
# ── Terminal 1: the cache server ──────────────────────────────────────────
mkdir -p ~/scratch/ciabatta-cache && cd ~/scratch/ciabatta-cache
ciabatta remote-cache init --port 8380

# Loopback only: this one is for you, not the network. (`init` writes
# 0.0.0.0, which is right for a shared cache and wrong for a local test.)
sed -i 's/bind: 0.0.0.0/bind: 127.0.0.1/' remote-cache.yaml

ciabatta remote-cache start          # holds this terminal
```

```bash
# ── Terminal 2: the daemon and your project ───────────────────────────────
# Move the web app off 8099 if something else is using it.
ciabatta daemon restart --port 9099

cd ~/code/my-project
ciabatta remote-cache login http://127.0.0.1:8380
ciabatta cache init --enable --remote http://127.0.0.1:8380

ciabatta build                       # first build: uploads

ciabatta cache clean --yes && rm -rf dist   # pretend to be a colleague's machine
ciabatta build                       # "restored from the remote cache"

ciabatta remote-cache status         # hit rate, storage, retention
```

Open `http://127.0.0.1:8380/` while it's running: that's the server's own admin
page, and on an `open` cache you can mint a credential there and immediately use
it with `ciabatta remote-cache login`.

Clearing the local store along with the build output is the whole trick: it
leaves the workspace looking like a fresh checkout, so the only place the
artifacts can come back from is the server.

**On the daemon's port.** `--port` picks the port a daemon _starts_ on; it does
not move one that's already running. A plain `ciabatta watch -p 9099` with a
healthy daemon on 80 quietly keeps using 80 — so change it with
`ciabatta daemon restart --port 9099`, or export `CIABATTA_DAEMON_PORT=9099`
before the first command that starts one. There's one daemon record
(`~/.ciabatta/daemon.json`), so there's one daemon at a time; the port moves,
rather than a second one appearing beside the first.

When you're done, Ctrl-C the server and `rm -rf ~/scratch/ciabatta-cache` —
everything it stored is under that directory, and the workspace's `cache.remote`
section is the only trace left in your project.

### Handing out ciabatta itself

A team on a shared cache already trusts one server and already talks to it on
every build, which makes it the obvious place to answer "is everyone on the same
ciabatta?".

```yaml
releases:
  version: "0.2.0"
  binaries:
    linux: /srv/ciabatta/ciabatta-linux-x86_64
    windows: /srv/ciabatta/ciabatta-windows-x86_64.exe
```

The server hashes those, mentions the version in every reply, and tells a client
on something older. Then:

```bash
ciabatta self update --check    # is there one?
ciabatta self update            # install it
```

The download is checked against the advertised SHA-256 before anything on disk
is touched. The **hash** decides, not the version string — rebuild and copy a
new binary over the same path and your team still gets updated, because what's
advertised is the content, which is also what the client verifies.

**One version for everybody.** To hold a repo to one ciabatta, name it at the
top of the **root** `ciabatta.yaml`:

```yaml
version: 0.12.4
```

Any other version then refuses to run its workflows, from the terminal, the web
app or an executor, and prints the command that installs the right one. The match
is exact. `--graph` and everything else that only looks still works. Leave
`version` out and any ciabatta will do. Versions before 0.12.4 ignore the setting.

Nothing updates automatically. A build tool that swaps its own binary out from
under a running CI job is a bad build tool; this notices, tells you, and waits
to be asked.

And it tells you loudly: every workflow run asks the remote cache its version,
and when it differs from yours the run opens with a boxed warning in the
terminal (a filled banner on the web app's run page) naming both versions. A
cache that isn't configured or can't be reached skips the check.

## Releases

A cache entry is found by what went _into_ a build, and ages out when nobody
asks for it. That's right for skipping work and wrong for shipping it: a deploy
wants "the files of v1.4.2", whatever the tree looks like today, still there
next month. A **release** is a labelled cache entry — the same verified
artifacts, shared through the same remote cache — stored under a name and a
version instead of its inputs, and **never evicted** by retention.

Two step kinds put releases on the graph:

```yaml
# packages/api/.ciabatta/workflows/build.yaml — runs in CI on a tag
steps:
  - name: compile
    run: make dist
  - name: publish
    kind: release-push
    needs: [compile]
    release:
      files: ["dist/**"] # relative to the step's directory

# packages/api/.ciabatta/workflows/deploy.yaml
steps:
  - name: fetch
    kind: release-pull # writes dist/ back where the push found it
  - name: ship
    needs: [fetch]
    run: ./scripts/deploy.sh dist/
```

```bash
ciabatta deploy --release v1.4.2    # fetch exactly that build, then deploy it
```

**The version is always explicit.** A push uses `release.version` if the step
sets one (with `{VAR}` substitution, e.g. `"{CIABATTA_TAG}"`), else
`$CIABATTA_RELEASE`, else the **git tag on HEAD** — so a tag build in CI
publishes under its tag with no configuration at all. A pull uses
`release.version` or `$CIABATTA_RELEASE`, which `--release <VERSION>` sets, and
never guesses: deploying "whatever was latest" is how the wrong build reaches
production.

**A release is immutable.** Re-running a push with the same files is a no-op,
so a retried CI job doesn't fail; pushing _different_ files under an existing
version is refused unless the step sets `release.overwrite: true`.

The release's **name** defaults to the step's sub-workspace (or the project's
name in a plain project), so a package's build and deploy workflows agree
without saying so; set `release.name` to fetch another package's release.
`release.into` puts pulled files somewhere other than the step's directory.

Releases work without a remote cache — they're kept in this machine's cache —
but they're meant to be shared: with a `cache.remote` configured, a push that
can't reach the server fails rather than quietly keeping the release to itself.

By hand:

```bash
ciabatta releases list                         # local and remote, newest first
ciabatta releases push v1.4.2 --file 'dist/**' # what a release-push step does
ciabatta releases pull v1.4.2 --into ./out     # what a release-pull step does
```

The remote cache's page groups releases by project under **Releases** (also at
`/releases`). Click a release to see the files in it, each with its own download
button, or take the whole release as a zip with **Download all**.
`/releases?project=<name or id>` links straight to one project.

## Offloading

Run a workflow on another machine — the workstation under the desk, the box
with the GPU, the Mac that can sign — by adding `--offload`. It runs there at
your commit, with your flags; its log streams back to your terminal, and the
files it built land in your checkout.

```bash
# On the build machine
ciabatta executor start

# Anywhere that uses the same remote cache
ciabatta build --offload
ciabatta build --offload-to gpu-box -e MODE=release
ciabatta build --offload-tag cuda,linux
```

It goes through [the remote cache](#the-remote-cache), which queues the jobs,
hands each to an executor, and keeps its log and outputs until you collect
them. The executor **pulls**: it asks the cache for work, so one behind a NAT
works as well as one next to the server. The cache connects to it once, to
pair.

### Pairing an executor

`ciabatta executor start` checks the firewall, announces the machine over mDNS
(the way a Chromecast does), and prints its address and a six-digit pairing
code. On the cache's page, **Executors** lists it under _On this network_ —
press **Add** and enter the code — or add it by address and code by hand.
Pairing takes a cache admin and is remembered across restarts.

The page shows whether each executor is _Ready_, _Running job N_ (with a link to
its log) or _Offline_, and when it was online over the last day, week or month.

### Picking an executor by tag

Open an executor on the page and give it **tags** for what it can do — `gpu`,
`macos-signing`, `arch=arm64`. Then pick by need rather than by name:

```bash
ciabatta train --offload-tag gpu              # the first free executor tagged gpu
ciabatta sign --offload-tag macos,signing     # one tagged with both
```

`--offload-tag` is repeatable or comma-separated, implies `--offload`, and the
executor needs every tag given; with `--offload-to` too, that executor must
have them. Tags are lower-case words without spaces, kept across restarts and
re-pairing, and setting them takes a cache admin. A job no paired executor
could take is refused straight away, listing each executor's tags; one whose
matching executors are offline waits in the queue for them.

| Flag               | What it does                                                                                      |
| ------------------ | ------------------------------------------------------------------------------------------------- |
| `--name NAME`      | What the cache calls it, and what `--offload-to` names. Defaults to the host name.                |
| `--allow-repo URL` | Only build repositories whose URL matches. Repeatable; globs allowed (`git@github.com:my-org/*`). |
| `--dir DIR`        | Keep its identity, pairing and checkouts here instead of `~/.ciabatta/oven`.                      |
| `--work-dir DIR`   | Where repositories and job checkouts go, if not `<dir>/work`.                                     |
| `--port PORT`      | The port it pairs on. Defaults to 8381.                                                           |
| `--no-mdns`        | Don't announce it on the network; add it by address.                                              |
| `--unpair`         | Forget its cache and wait to be paired again.                                                     |
| `--insecure`       | Don't verify the cache's TLS certificate.                                                         |

It needs **8381/tcp** inbound (only while pairing), **5353/udp** for mDNS (only
to be found automatically), and outbound access to the cache's port. On ufw:
`sudo ufw allow 8381/tcp && sudo ufw allow 5353/udp`.

### What runs, and what comes back

The executor builds a **commit**, so ciabatta refuses to offload uncommitted
changes to tracked files, or a commit that isn't on a remote branch yet. The
executor clones the URL of the remote your branch tracks, with its own git
credentials (it never prompts), and checks the commit out on its branch — so
`CIABATTA_BRANCH`, `CIABATTA_COMMIT` and `CIABATTA_PATH` match a local run.
`--only`, `--solo`, `--filter`, `-e`, `--force` and arguments after `...` go
with it. Your local `.env` doesn't: the run sees the executor's environment,
the repository's committed env files, and your `-e` flags.

When the job ends, every file its steps declare as cache `outputs` comes back
into `offloaded/<job number>/`, so variants of one commit land side by side.
The run sees that number as `CIABATTA_EXECUTION_NUMBER`. Set
`workspace.offload_dir` in the root config to put them elsewhere.

Outputs travel 16 at a time, and the job's log says how far they have got. An
upload that fails or stalls is tried again, and cancelling works at this point
too: the job ends as cancelled, and its message says how the run itself went.

```bash
ciabatta offload list         # this project's recent jobs (--all: every project's)
ciabatta offload logs 12      # follow a job's log, then fetch its outputs
ciabatta offload fetch 12     # download a finished job's outputs again
ciabatta offload cancel 12    # stop it — Ctrl-C only stops watching
```

The executors themselves, from any machine that uses the cache:

```bash
ciabatta executor list               # what's online to run on (--all: offline ones too)
ciabatta executor status gpu-box     # what it's doing, and when it was last online
ciabatta executor stop gpu-box       # cancel the job it's running; it takes the next one
ciabatta executor remove gpu-box     # unpair it from the cache
```

A cancelled job stops within seconds, including anything it started in the
background. After every job the executor deletes the checkout and tidies its
copy of the repository; copies unused for 30 days are removed.

> **Security.** An executor runs whatever it is sent, as the user it runs as.
> Anyone with write access to the cache can send it a job (read-only tokens
> can't) — on an `open` cache, that's anyone who can reach it. Run executors
> under their own account, use `--allow-repo`, and pair on a network you trust:
> the executor's credential is handed over in plain HTTP at pairing.

The messages between the three are defined once, in
[`proto/oven.proto`](proto/oven.proto), and sent as JSON.

## Environment files

Four rules, in the order they apply:

1. **`.env` is the default.** A workspace that says nothing gets `.env` from its
   own directory. Nobody should have to configure the conventional thing.
2. **`env_file` overrides it** — and _replaces_ it rather than adding to it,
   which is what "use this file instead" has to mean to be useful for keeping
   dev and prod settings apart.
3. **`env_default` is where a missing `.env` comes from.** `.env` is gitignored,
   so a fresh checkout doesn't have one; the checked-in template does. Naming it
   means ciabatta generates the `.env` rather than failing on a variable the
   developer has never heard of. A conventional template that's simply _there_
   — `.env.default`, `.env.example`, `.env.sample`, `.env.template` — counts
   without being declared: committing one has already said what the variables
   are. Generation happens at the start of a run, for the project and for every
   sub-workspace it touches, and never overwrites a file that exists.
4. **One environment per run, found by a search** from the terminal, through
   the workflow's own env files, then from the workspace you ran in up to the
   root. The first source to set a variable wins. See
   [How a value is chosen](#how-a-value-is-chosen).

`required_env` resolves up that same chain. A sub-library that needs `API_URL`
does **not** have to document it if the workspace above it already does —
demanding a template from every package that reads a shared variable would be
asking the same question once per package, and would make declaring it once
impossible. A run is refused only when _nothing_ provides the variable: not the
package's own files, not any enclosing workspace's `.env` or checked-in
template, and not the environment the command is running in. Then the error says
where to put it:

```
Error: 'lib' declares environment variable(s) its build can't run without, and
nothing provides it: API_URL.

Looked in this workspace and every one enclosing it — their `.env` files, their
checked-in templates, and the environment this command is running in.

Set it in the environment, or write it down where whoever needs it will find it:

    packages/lib/.env   just this package
    .env                every package under the root
```

```yaml
workspace:
  env_file: .env # the default; set it to override
  env_default: .env.default # the checked-in template
```

And one requirement that follows from the third: **a workspace whose workflows
declare `required_env` must declare `env_default`.** Not bureaucracy — it's what
makes rule 3 possible. A repo where the required variables are written down
somewhere reviewable is a repo a new person can build; one where they aren't is
a repo where the answer lives in somebody's shell history.

### How a value is chosen

Every variable is decided once per run, and every step sees that value. The
search runs top to bottom; **the first source that sets the variable wins**,
and everything below it is ignored for that variable:

```
1. the terminal                     shell, CI, git-derived CIABATTA_*, -e KEY=VALUE
2. workflow env files               env_file: on a workflow, e.g. .ciabatta/.env.{DEPLOY_ENV}
3. the workspace you ran from       .env (or the elected profile copied into it)  >  .env.default
4. each enclosing workspace         .env (or the elected profile copied into it)  >  .env.default
   …
5. the monorepo root                .env (or the elected profile copied into it)  >  .env.default
```

- **The terminal always wins.** Exporting a variable, or passing
  `-e KEY=VALUE`, overrides every file, for that run only.
- **Workflow files come next.** A workflow that names its own `env_file` (say,
  per deploy target) is more specific than any workspace's `.env`. An
  `env_file` whose `{PLACEHOLDER}` is unset is skipped.
- **Where you run from matters.** `cd packages/api && ciabatta build` searches
  `packages/api` first, then each workspace above it, then the root. Run from
  the root and only the root's files are searched. A sibling package's files
  are never searched.
- **Within one workspace,** the `.env` beats the defaults file — `env_default`
  if declared, otherwise a `.env.default` beside the `.env`. An elected profile
  _is_ the `.env`: it's copied in (see [Env profiles](#env-profiles)). A `.env.example` is never a
  source of values, because it often holds placeholders.
- **Nothing found?** The variable is unset. If it's in `required_env`, the run
  stops before any step executes and names it.

The **profile** is chosen before the search starts: `--env-profile <name>` on
the command line (or the run launcher's profile picker), else
`CIABATTA_ENV_PROFILE` from the terminal. Without either, the `.env` is read as
it is — which may itself be a copy of a profile elected earlier with
`ciabatta env use`, and the report says so.

The report printed before every run (and by `--dry-run`) shows the search order,
then groups the variables by the file they came from. Each group has a header
naming the source and why it won, colour-coded by kind in a terminal: magenta
for the terminal, blue for workflow files, cyan for profile files, green for
`.env` files, dim for defaults, yellow for a deprecated `workspace.env` table, red for
required variables nothing set. The run page shows the same reasons when you
hover over or select a variable:

```
$ cd packages/api && ciabatta build --env-profile staging
Environment for 'build' — 4 variable(s) this run depends on
  profile: staging — --env-profile staging on the command line, so each workspace's .ciabatta/.env.staging is copied into its .env
  precedence: terminal > packages/api/.ciabatta/.env.staging > .env > .env.default (first to set it wins)
  packages/api/.ciabatta/.env.staging (profile staging) — the elected profile, copied into this workspace's .env and searched in its place
    API     staged
    SHARED  from-api-staging  [overrides .env · used by api:hello]
  .env — the first .env in the search (from where the run started, up to the root) to set these
    REGION  global            [overrides .env.default]
  .env.default (defaults) — nothing searched before it sets these
    TIER    dev
```

`ciabatta watch` sources the same files a run would — searched from the
workspace you're in up to the root, with the active env profile's file standing
in for each `.env` — and prints the profile, the files and what it resolved
before the command starts, so a watched dev server and a `dev` workflow step
can't quietly see different environments. `ciabatta watch --env-profile staging
"npm run dev"` elects a profile first, exactly as a run's `--env-profile` does.

### Env profiles

A profile is a whole `.env` for one situation, kept in a workspace's
`.ciabatta/` folder as `.env.<name>`: `.ciabatta/.env.dev`,
`.ciabatta/.env.prod`, `packages/api/.ciabatta/.env.staging`. Electing one
copies it into the `.env` of every workspace that has it:

```bash
ciabatta env show build                  # what `ciabatta build` would see, and nothing run
ciabatta env list                        # the profiles here, and what each .env is now
ciabatta env use dev                     # copy each .ciabatta/.env.dev into its .env
ciabatta env use dev --dry-run           # say what would be copied, change nothing
ciabatta build --env-profile dev         # the same copy, then the run
```

- **The `.env` is replaced, not merged.** A profile holds the whole
  environment for its situation.
- **What was there is backed up first** to `.env.bak` (or the next free
  `.env.bak.1`, `.env.bak.2`, …, so an earlier backup is never overwritten).
  The exception is a `.env` that's an unedited copy of a profile: the profile
  file can always make it again, so switching between profiles doesn't pile up
  backups. Add `.env.bak*` to `.gitignore`; ciabatta warns when git would pick
  a backup up.
- **The copy says where it came from** in its first line, so `ciabatta env
list` and the report before each run can tell you which profile `.env` is.
  Edit the profile file, not the copy: electing it again replaces the copy.
- **A `--dry-run` copies nothing**, but reports the values the run would see:
  while a profile is elected, its file stands in for the `.env` in the search.

The profile in force reaches the steps as `CIABATTA_ENV_PROFILE`. Templates
(`.env.example`, `.env.default`, …) and backups are never profiles.

## Build features

A **feature** is a build-shaping switch: telemetry compiled in or not, the new
UI or the old one, the fast test suite or the slow one. Any environment variable
named `CIABATTA_FEAT_<NAME>` is one.

```bash
CIABATTA_FEAT_NEW_UI=1 ciabatta build
```

There is nothing to declare. The name after the prefix is the feature — `new_ui`
above — matched case-insensitively with `-` and `_` treated alike. A value that
is empty, `0`, `false`, `no` or `off` turns the feature _off_; anything else
turns it on. The same variable set in any `.env` file the run sources counts
exactly the same, because features are read after the whole `env_file` chain has
been layered in.

A run says what it saw before it starts a step:

```
[build] features: new_ui (off: telemetry)
```

Steps gate on them the way they gate on anything else, with the feature spelled
as a feature rather than as a variable:

```yaml
steps:
  - name: bundle-new-ui
    run: yarn build:next
    when: "feature.new_ui"

  - name: bundle-legacy
    run: yarn build
    skip_if: "feature.new_ui"
```

`!feature.x` negates, and `CIABATTA_FEAT_NEW_UI` still works if you prefer to
write the variable out. Every step also gets `CIABATTA_FEATURES` — the enabled
features, sorted and comma-separated — for scripts that want to pass the whole
set on to something else rather than test one name.

**Features are part of the cache key, and you don't have to remember that.**
An artifact built with a feature on is not reusable by a build with it off, and
before this the only way to say so was to list the variable under `cache.env` —
where one forgotten line meant a build silently served the other
configuration's artifacts. Anything named with the prefix is in the key by
construction. A feature explicitly turned _off_ is deliberately not in the key:
`CIABATTA_FEAT_X=0` produces the same artifacts as never mentioning `X`, and
giving them different keys would cost a rebuild to prove they were the same.

## Converting a script

A workflow step _is_ a script. The only thing ciabatta adds is the declarations around
it — and that's the part nobody wants to write by hand.

```bash
ciabatta convert --script scripts/build.sh
```

It reads the script and does the tedious part: the tools it calls, the
environment variables it reads (and which have no fallback, so they belong in
`required_env`), the files it writes, and the description sitting in its own
header comment. Everything it finds is printed for review before it's written,
and what it can't infer it leaves marked rather than guessing.

## Credentials

When a registry has **no** `login_script` and no `login` override, Ciabatta reads
per-registry credentials from the environment:

```
CIABATTA_<REGISTRY>_USER    CIABATTA_<REGISTRY>_PASS
```

`<REGISTRY>` is the registry's section name, uppercased — so `[registries.nexus]`
uses `CIABATTA_NEXUS_USER` / `CIABATTA_NEXUS_PASS`. They're applied per type:

- **Nexus (raw) / Artifactory** — sent as HTTP basic auth on the upload/download.
- **Nexus (npm)** — written to a throwaway npmrc for `npm publish` and `npm pack`;
  prefers a `CIABATTA_<REGISTRY>_TOKEN`, otherwise basic auth from `_USER` / `_PASS`.
- **Nexus (PyPI)** — passed through the environment to `twine upload` and
  `pip download`, so they stay out of the logged command line.
- **Docker** — `docker login <host> -u $USER --password-stdin`.
- **ECR** — auto-login via `aws ecr get-login-password` (no credentials needed).
- **S3** — uses the standard AWS credential chain (`AWS_ACCESS_KEY_ID`, …).

## Analyze

`ciabatta analyze` maps how your repository is wired together and serves an
interactive dependency graph laid out in columns:

```
[requirements] →  dependencies   →   internal packages   →   publish points
 (optional)       (crates.io,         (your crates,            (crates.io, plus
                   npm, pip,           npm/python packages,      ciabatta-managed
                   dockerhub)          workspaces, modules)      registries)
```

It scans `Cargo.toml`, `package.json`, `requirements.txt` / `pyproject.toml`,
`Dockerfile`s, and `.gitlab-ci.yml` (its `image:` / `services:` container
images) for external dependencies, identifies the internal packages in the repo,
and derives publish points from your `kind: push` steps (and a publishable crate →
crates.io). The result is written as JSON and shown at
`http://oven.localhost/analyze`, where you can sort, filter and click through the
graph. You can also rescan from that page.

**Accurate Rust versions.** A `Cargo.toml` dependency is only a _requirement_
(`serde = "1"`), so `analyze` reads the workspace `Cargo.lock` and shows the
concrete version cargo actually locked (`serde 1.0.228`), keeping the original
requirement alongside it. The lockfile is also how it tells your own crates
apart from crates.io: a workspace member or a `path`/`git` dependency is
classified as **internal** rather than being drawn as an external crates.io box,
so internal-crate edges no longer masquerade as third-party dependencies.

**Structure tab.** The view has a **Structure** tab showing the repository's
folder tree, pruned to just the folders that contain a dependency manifest
(`Cargo.toml`, `package.json`, `pyproject.toml`, …). Click a folder — or a
manifest within it — to see the package it defines, its resolved dependencies
(internal and external), and where it publishes; every entry links back into the
graph.

**Publish scripts.** Developers often publish from shell scripts, so `analyze`
also reads `.sh` files (anywhere in the tree, plus `.ciabatta/` and any script
referenced by your config) and turns registry-push commands into publish points:
`docker`/`podman push`, `aws s3 cp`/`sync`, `cargo publish`, `npm`/`yarn
publish`, `twine upload`, `helm push`, and `curl` uploads (`-T` / `--upload-file`
/ `PUT`). Each is wired to the package that owns the script, and — unlike a
ciabatta push step — is **not** flagged as ciabatta-managed.

```bash
ciabatta analyze                 # write JSON + open the view at oven.localhost/analyze
ciabatta analyze --no-serve      # just write ciabatta-analyze.json
ciabatta analyze --check-vulns   # also query OSV for known vulnerabilities
ciabatta analyze --requirements reqs.txt --trace trace.csv   # requirements column
```

**Workspaces.** A `Cargo.toml` `[workspace]`, a `package.json` `workspaces`
field, or a `pyproject.toml` `[tool.uv.workspace]` is detected as a workspace:
its members are linked to the root and tagged so you can filter by workspace.

**File data.** Every scanned file is tracked with its kind, ecosystem, size,
content hash, owning package, and any declared workspace members — browse them
with the **Files** button in the view.

**Filtering.** The view has live filters for name search, category, ecosystem,
and workspace, so you can focus on one corner of a large graph.

**Graph layout options.** The graph toolbar lets you retune the picture without
re-running: switch between a **columns →** and **rows ↓** layout, sort each
column by name / connections / version, pick **curved**, **straight**, or
**stepped** edges, **group internal packages by workspace**, **hide orphans**
(nodes with no visible edge), **size nodes by their number of connections**, and
zoom in / out / fit.

**Managed publish points.** Publish points that come from a ciabatta push step are
flagged **🍞 managed by ciabatta**, distinguishing them from inferred ones like
crates.io.

**Requirements & traceability.** Point `analyze` at a _requirements file_ (one
requirement per line, `id` or `id, description`) to add a leftmost
**Requirements** column. A _trace file_ — a CSV of `requirement,file`
connections — wires each requirement to the internal package that owns the
traced file(s), threading requirements through to the rest of the graph. Both
can be set on the command line or in config:

```yaml
analyze:
  requirements: docs/requirements.txt
  trace: docs/trace.csv
```

The web view is fully self-contained (no external assets or network needed,
unless you pass `--check-vulns`).

Scanned files are content-hashed into `.ciabatta/.cache/analyze.json`, so
re-running `analyze` only re-parses the manifests that actually changed (it
reports e.g. `cache: 4 reused, 1 parsed`).

## Watch

`ciabatta watch <command>` runs a command, captures everything it writes to
stdout and stderr, and serves a **live, searchable web view** of the logs — handy
for dev servers, long builds, test runners, or any chatty process you'd rather
scan in a browser than in a scrollback buffer.

```bash
ciabatta watch "npm run dev"                 # stream a dev server's logs
ciabatta watch -t error -t "panic" "cargo test"   # notify on matching lines
ciabatta watch --env-profile staging "npm run dev" # elect a profile first
ciabatta watch --list            # every session the daemon is running
ciabatta watch --attach 3        # tail session 3 (Ctrl-C only detaches)
ciabatta watch --stop 3          # stop session 3
ciabatta watch --triage 3 4      # compare two sessions' logs
```

The command runs through your shell, so pipes, `&&`, and redirects work — quote
the whole command when you use them. The view opens in your browser at
`http://oven.localhost/watch/<id>` (suppress with `--no-open`), and
keeps serving after the command exits so the logs stay browsable. The status pill
shows whether it's running or how it exited.

- **Search** — type one or more terms (comma/space separated) and match **any**
  (OR) or **all** (AND) of them; filter by stdout/stderr, or switch on regex.
  Search runs server-side over the whole buffer, so history that has scrolled out
  of the live view is still findable. Matches are highlighted.
- **Live tail** — new lines stream in automatically; toggle "follow tail" to stop
  auto-scrolling while you read.
- **Bookmarks ("points")** — hover any line and click ★ to save it with a label.
  Click a bookmark to jump back to it. Each bookmark snapshots the line's text, so
  it stays viewable even after the line scrolls out of the buffer.
- **Triggers** — add a phrase (or regex) and get notified whenever a new matching
  line appears: a desktop notification (Web Notifications, permission asked once),
  an in-page toast with a sound, **and** the matching line printed with a terminal
  bell in the console where `ciabatta watch` is running. Seed triggers up front
  with `-t`/`--trigger` (repeatable) or add them live in the sidebar, which also
  keeps a running hit count and a feed of recent matches.

Bookmarks and triggers **persist to disk** under `~/.ciabatta/watch/`, keyed by
the command, so they come back the next time you watch the same command. Log
lines themselves are never written to disk. The in-memory buffer is bounded
(`--max-lines`, default 200,000); older lines are dropped once it's full.

Useful flags:

- `-t, --trigger PHRASE` — notify on lines containing this phrase (repeatable).
- `-p, --port PORT` — the ciabatta daemon's port (default: 80, falling back to `8099`).
- `--stop ID` — stop a running session. Ctrl-C on `ciabatta watch` only
  detaches from it; the command keeps running in the daemon.
- `--max-lines N` — cap the in-memory log buffer (default `200000`).
- `--triage [A B]` — open triage on two sessions (see below).
- `--no-open` — don't open the browser automatically.

### Triage: what did one log say that the other didn't?

Triage compares any two watch sessions — typically a run that worked and one
that didn't — and sorts their lines into what only one printed. On the Watch
page, tick two sessions and press **Triage**, or run `ciabatta watch --triage 3 4`.
Either way you land on `/triage?a=3&b=4`, so a comparison can be bookmarked or
shared. The older session is A. `--triage` with no ids starts on the two newest
sessions, and the pickers at the top of the page change either side.

A plain diff is useless here: no two runs print byte-identical lines. So triage
matches lines by their _shape_. Timestamps (ISO, syslog, bare times), dates,
UUIDs, IP addresses, `0x` addresses, hex ids and numbers are masked out, and
case and whitespace are folded. `12:01:33 GET /user/42 in 35ms` and
`12:04:10 GET /user/7 in 112ms` count as the same line. Each shape then lands
in one of five tabs:

| Tab                       | Means                                                                                                                                                                                                                                                      |
| ------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Only in A / Only in B** | One log printed it and the other printed nothing like it. Usually what you're looking for.                                                                                                                                                                 |
| **Reworded**              | No exact match, but a close one on the other side, paired by fuzzy similarity (word-order-aware) and shown with the differing words highlighted: `connected to primary` vs `connected to replica`. The slider sets how alike a pair must be (default 75%). |
| **Count changed**         | In both, but at least twice as often in one: `retrying upstream` 2× vs 12×.                                                                                                                                                                                |
| **Shared**                | In both, about as often. This is the noise triage sets aside.                                                                                                                                                                                              |

Every line shows how often it occurred and links to where it was printed, so
you can open the session's log at that line and read the lines around it. If a
log has a prefix the built-in masks don't recognise, such as `[worker-3]`, cut it out with
**Also ignore (regex)**.

Triage works on sessions that are still running. With **Live** on (the default
while either session is running), the comparison re-runs whenever either
session prints something, and only then. Any line shape that wasn't there when
you started is marked **NEW**, moved to the top of its tab and counted on the
tab, so a fresh error shows up as soon as it's printed. Shapes that are
already listed show how many times they've occurred since. **Mark all seen**
resets that starting point.

## CI variables

On a supported CI system Ciabatta resolves these and prints them at startup:

| Variable                | Meaning                     |
| ----------------------- | --------------------------- |
| `CIABATTA_BRANCH`       | Current branch              |
| `CIABATTA_COMMIT`       | Commit SHA                  |
| `CIABATTA_TAG`          | Tag, if the build is tagged |
| `CIABATTA_BUILD_NUMBER` | CI build/run number         |

Pass any of them explicitly with `-e CIABATTA_BRANCH=main` to override what was
detected — handy for local runs.

### `CIABATTA_ENV=local`

Set `CIABATTA_ENV=local` (or pass `--local`) to resolve `CIABATTA_BRANCH` /
`_COMMIT` / `_TAG` / `_BUILD_NUMBER` from your **local git** repository instead
of a CI system — so `ciabatta push` / `pull` just work on a dev machine without
having to pass `-e` on every invocation:

```bash
export CIABATTA_ENV=local
ciabatta release
```

**`ciabatta pull` finds the best commit for your branch** (in both local and CI
mode): if the exact commit has no published artifact, it walks the branch's git
history and pulls the most recent commit that does (over HTTP registries like
Nexus). This just needs the branch history to be available — a normal CI checkout
has it; it tries the branch ref, then `origin/<branch>`, then `HEAD`.

## The daemon and the web app

Every browser-facing feature — todo, watch, run, analyze and the AI mind map
— is served by **one background daemon** on **one port**, at
**`http://oven.localhost`**. Each is a page in a single web app rather than a
separate server on its own port.

There's nothing to set up for the name: every `*.localhost` name resolves to
your own machine on its own — browsers and curl do it themselves, on Linux,
macOS and Windows — so there's no hosts-file entry to add and nothing that needs
root or admin. (`.local` is avoided on purpose: it belongs to mDNS/Bonjour, and
a hosts entry for it can be slow or ignored.) Set `CIABATTA_WEB_HOST=127.0.0.1`
for a browser that doesn't resolve `*.localhost`.

The port is left off because the daemon asks for **port 80** first. When it
can't have it, it uses **8099** — `http://oven.localhost:8099` — and the
command that started it says why, once:

- **Linux** keeps ports below 1024 for root. Allow ciabatta once (again after
  each upgrade, since a new binary loses it), then restart the daemon:

  ```bash
  sudo setcap cap_net_bind_service=+ep "$(which ciabatta)"
  ciabatta daemon restart
  ```

- **macOS** and **Windows** allow it as is, unless something else already has
  port 80 (on Windows, `netsh http show servicestate` lists who).

`ciabatta daemon status` prints the address it ended up on, and the reason when
it isn't 80.

You almost never start it by hand. Any command with a web view checks for a
running daemon and launches one in the background if there isn't one:

```bash
ciabatta todo        # starts the daemon if needed, opens http://oven.localhost/todo
ciabatta watch make    # reuses the same daemon, opens /watch/<id>
```

| Page         | What it does                                                                                               |
| ------------ | ---------------------------------------------------------------------------------------------------------- |
| `/`          | Landing — every project the daemon knows, to pick one (also the logo), plus the global todo list.          |
| `/dashboard` | The selected project at a glance: runs in progress, watch sessions, open todos, the cache, and its README. |
| `/readme`    | The selected project's `README.md`, rendered.                                                              |
| `/todo`      | Your personal task list (global, not per-project).                                                         |
| `/watch`     | Watch sessions; `/watch/<id>` is one session's live log (`?line=N` opens it at line N).                    |
| `/triage`    | Compare two watch sessions' logs (`?a=<id>&b=<id>`).                                                       |
| `/run`       | Runs; `/run/<id>` is a live graph of one.                                                                  |
| `/analyze`   | The dependency graph.                                                                                      |
| `/ai`        | The architecture mind map and background assistant jobs.                                                   |

### Managing it

```bash
ciabatta daemon status     # is it running, and where
ciabatta daemon stop       # stop it (background work stops with it)
ciabatta daemon restart
ciabatta daemon logs -f    # follow ~/.ciabatta/daemon.log
ciabatta daemon serve      # run it in the foreground, e.g. to debug startup
```

Left alone, the port is 80, falling back to 8099; `CIABATTA_DAEMON_PORT` or
`-p` on any command pins one instead (and then only that one is tried). `CIABATTA_BIND_HOST=0.0.0.0` exposes it beyond loopback — see
the security note below before you do that.

### Projects

One daemon serves every checkout you use. Each command registers its working
directory, and the project switcher in the top bar picks which one the
per-project pages are showing. The todo list is deliberately _not_ scoped: it
lives in `~/.ciabatta/todos.json` and follows you between repos.

### The daemon owns your work

`ciabatta watch` and `ciabatta <workflow> --gui` hand the work to the daemon rather
than running it in your terminal. That means:

- **Ctrl-C on `ciabatta watch` detaches, it doesn't kill.** The command keeps
  running and stays live in the browser. Stop it for real with
  `ciabatta watch --stop <ID>` or the Stop button.
- `ciabatta <workflow> --gui` returns as soon as the run starts. Closing the
  terminal — or the laptop — doesn't abandon a run mid-flight.
- Stopping the daemon stops everything it owns.

### Security

The daemon is long-lived and its API can start processes, so every
state-changing route requires a bearer token. It's generated at startup and
stored in `~/.ciabatta/daemon.json` (mode `0600`); the web app receives it in
the served page, and the CLI reads it from that file. `GET /api/health` is the
only unauthenticated route.

This matters most with `CIABATTA_BIND_HOST=0.0.0.0`: without the token, anyone
who could reach the port could run commands as you. Keep it on loopback unless
you have a reason not to.

## Editors

Ciabatta's config files are full of references to things defined in other
packages' files — the workflow a `needs:` points at, the tool a `requires:`
expects the root to know how to install, the registry a `push` step publishes
through. Get one wrong and the feedback arrives at build time, in someone
else's terminal.

The extensions in [`editors/`](editors/) move that feedback to the moment you
type it. There are two halves, and they know different things:

**JSON Schemas** describe the shape of the files — every field, what it takes,
what it's for. They're plain JSON Schema in [`editors/schemas/`](editors/schemas/),
so they need no binary and work in any editor with YAML support. A test in this
crate compares them against the serde structs field by field, so the
documentation you get while typing is the format ciabatta actually reads.

**`ciabatta lsp`** is the other half: a language server, and a subcommand of
the CLI you already have. It knows what a schema can't — which sub-workspaces
_this_ monorepo contains, which workflows they define, which tools the root
promises to install:

```yaml
# .ciabatta/workflows/build.yaml
needs:
  - proto:g # → proto:generate    Generate the protobufs
  -  # → common            The shared library crate
```

```
needs: [protos]
        ~~~~~~
No sub-workspace here defines `protos`. Did you mean `proto`?
```

A step's `needs:` offers the steps in that file; a workflow's `needs:` offers
the other packages' workflows. Two fields spelled the same way that mean
different things, which is exactly the pair worth having an editor keep
straight.

| Editor  | Install                                                                                                        |
| ------- | -------------------------------------------------------------------------------------------------------------- |
| VS Code | `ciabatta-vscode.vsix`, plus `cargo install ciabatta` for the server. See [`editors/vscode`](editors/vscode/). |
| Zed     | The extension from a checkout, plus one settings block for the schemas. See [`editors/zed`](editors/zed/).     |

Neither extension contains any knowledge of the format, which is why they
can't disagree with each other or with the build.

The VS Code extension isn't on the Marketplace, so there are three places to
get the `.vsix`, all of them the same file:

- **A running daemon** serves it at `oven.localhost/extensions`, and the
  Editors page of the web app has a download button. This is the copy built
  from the commit that built the binary, so the extension and the
  `ciabatta lsp` it launches can't be different versions.
- **The [releases page](https://github.com/forsyth-creations/ciabatta/releases/latest)**,
  alongside the binaries, and the [project site](https://forsyth-creations.github.io/Ciabatta/#editors)
  links straight at it.
- **A checkout**, with `yarn workspace ciabatta-vscode build`, which writes
  `editors/dist/ciabatta-vscode.vsix`.

Then either drag the file onto the Extensions panel or run
**Extensions: Install from VSIX…**.

## Web frontend

Three separate front ends live in this repo:

- **`tool_frontend/`** — the daemon's web app described above (React, MUI,
  TanStack, React Flow). It's compiled into the binary, so a release is still a
  single file. Build it with `yarn workspace ciabatta-tool-frontend build`;
  `yarn dev` inside `tool_frontend/` gives HMR against a running daemon.
- **`remote-cache-web/`** — the remote cache server's admin app (React, MUI,
  MUI X Charts), also compiled into the binary. Build it with
  `yarn workspace ciabatta-remote-cache-web build`; `yarn dev` inside it
  proxies `/api` to a cache server on 8380 (or `CIABATTA_CACHE_URL`).

Both apps draw run graphs with **`packages/graphs/`** (`@ciabatta/graphs`) —
the react-flow canvas, the layered layout and its routed wires, and the step
node — so a build opened from the cache looks exactly like a run on the
daemon. It's linked TypeScript source with no build step of its own; each app
compiles it in.

- **`frontend/`** — the public docs site on GitHub Pages, with download links
  and usage instructions. See the
  [project site](https://forsyth-creations.github.io/Ciabatta/).

Building the Rust binary without them still works: the daemon and the cache
server each serve a placeholder page telling you to run the yarn build, and the
daemon's Editors page offers no download and points at the releases instead. CI and the release workflow
always build them first.

### Building it all

Ciabatta builds itself. `.ciabatta/workflows/build.yaml` orders the web app and
the extension ahead of the binary that embeds them, so one command does the
whole graph:

```bash
ciabatta build     # web app, extension, website, then the binary
ciabatta test      # fmt, clippy, the suite — exactly what CI gates on
```

That is also what CI runs, on all three platforms, which is why there is no
second list of build steps in `.github/workflows/ci.yml` to drift away from
this one. A checkout with no `ciabatta` on PATH bootstraps the same way CI
does — `cargo build --release` first, then the commands above — or drives the
JS half alone with `yarn build`.

## License

Licensed under the [MIT License](LICENSE).

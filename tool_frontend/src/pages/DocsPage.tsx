/**
 * The manual, shipped inside the app.
 *
 * Docs live here rather than only in the README because of where this app runs:
 * it is embedded in the `ciabatta` binary and served by a daemon on loopback,
 * often on a machine that is mid-build, offline, or running a version that
 * isn't whatever `main` says today. Documentation that ships in the same
 * bundle as the UI can't drift from the UI, and is readable without leaving
 * the tab.
 *
 * Scope is deliberately "how do I use this app, and what is the API underneath
 * it" — not a copy of the README's install/CLI material, which belongs with the
 * CLI. Where a page has a CLI equivalent, this says so and stops there.
 *
 * The section list drives both the table of contents and the body, so a new
 * section can't be added to one and forgotten in the other.
 */

import CheckIcon from "@mui/icons-material/Check";
import ContentCopyIcon from "@mui/icons-material/ContentCopy";
import DownloadIcon from "@mui/icons-material/Download";
import {
  Alert,
  Box,
  Button,
  Chip,
  Divider,
  GlobalStyles,
  Grid2 as Grid,
  List,
  ListItemButton,
  ListItemText,
  Stack,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableRow,
  Typography,
  useMediaQuery,
  useTheme,
} from "@mui/material";
import { Link } from "@tanstack/react-router";
import { Fragment, useRef, useState } from "react";
import type { ReactNode } from "react";

import { DocsSearch } from "../components/DocsSearch";
import { PageHeader } from "../components/Page";
import { useEditorExtensions, useHealth } from "../api/queries";
import { monoFontStack } from "../theme";

/** Clears the fixed app bar when the browser jumps to an anchor. */
const ANCHOR_OFFSET = 84;

// ─── Small typographic helpers ──────────────────────────────────────────────

/** Inline code: paths, endpoints, commands mentioned mid-sentence. */
function C({ children }: { children: ReactNode }) {
  return (
    <Box
      component="code"
      sx={{
        fontFamily: monoFontStack,
        fontSize: "0.875em",
        px: 0.5,
        py: 0.125,
        borderRadius: 0.5,
        bgcolor: "action.hover",
        wordBreak: "break-word",
      }}
    >
      {children}
    </Box>
  );
}

/** A block of shell or YAML to copy. */
function Pre({ children }: { children: string }) {
  return (
    <Box
      component="pre"
      sx={{
        fontFamily: monoFontStack,
        fontSize: 13,
        lineHeight: 1.6,
        p: 1.5,
        my: 2,
        borderRadius: 1,
        border: 1,
        borderColor: "divider",
        bgcolor: "action.hover",
        overflowX: "auto",
      }}
    >
      {children}
    </Box>
  );
}

function P({ children }: { children: ReactNode }) {
  return (
    <Typography
      variant="body2"
      sx={{ mb: 1.5, maxWidth: "78ch", lineHeight: 1.7 }}
    >
      {children}
    </Typography>
  );
}

function Bullets({ items }: { items: ReactNode[] }) {
  return (
    <Box component="ul" sx={{ pl: 3, mb: 2, maxWidth: "78ch" }}>
      {items.map((item, index) => (
        <Typography
          key={index}
          component="li"
          variant="body2"
          sx={{ mb: 0.75, lineHeight: 1.7 }}
        >
          {item}
        </Typography>
      ))}
    </Box>
  );
}

/**
 * A two-column table of config fields and what they do.
 *
 * A bulleted list of twenty settings scans as prose and reads as none: the
 * thing you came for is a name, and a name in a column is findable.
 */
function FieldTable({ rows }: { rows: [string, string][] }) {
  return (
    <Box
      sx={{
        my: 2,
        maxWidth: "78ch",
        border: 1,
        borderColor: "divider",
        borderRadius: 1,
      }}
    >
      <Table size="small">
        <TableBody>
          {rows.map(([field, meaning]) => (
            <TableRow key={field}>
              <TableCell
                sx={{
                  fontFamily: monoFontStack,
                  fontSize: 13,
                  fontWeight: 600,
                  verticalAlign: "top",
                  whiteSpace: "nowrap",
                  // A literal 1 would be 100% in MUI's shorthand, which hands
                  // the whole table to the names column.
                  width: "1%",
                }}
              >
                {field}
              </TableCell>
              <TableCell sx={{ verticalAlign: "top" }}>
                <Typography
                  variant="body2"
                  color="text.secondary"
                  sx={{ lineHeight: 1.6 }}
                >
                  {meaning}
                </Typography>
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </Box>
  );
}

function SubHeading({ children }: { children: ReactNode }) {
  return (
    <Typography variant="h3" sx={{ mt: 3, mb: 1 }}>
      {children}
    </Typography>
  );
}

// ─── The API reference table ────────────────────────────────────────────────

interface Endpoint {
  method: "GET" | "POST" | "DELETE";
  path: string;
  note: string;
}

interface EndpointGroup {
  name: string;
  /** Whether these routes want a `?project=<id>` (or a `project` field). */
  scoped: boolean;
  endpoints: Endpoint[];
}

const ENDPOINTS: EndpointGroup[] = [
  {
    name: "Daemon",
    scoped: false,
    endpoints: [
      {
        method: "GET",
        path: "/api/health",
        note: "Liveness, version, pid. The one route with no token.",
      },
      {
        method: "POST",
        path: "/api/shutdown",
        note: "Ask the daemon to exit gracefully.",
      },
      {
        method: "GET",
        path: "/api/projects",
        note: "Registered checkouts, newest first.",
      },
      {
        method: "POST",
        path: "/api/projects",
        note: "Register a checkout by path.",
      },
      {
        method: "DELETE",
        path: "/api/projects/{id}",
        note: "Forget a checkout. The files are untouched.",
      },
    ],
  },
  {
    name: "Todo",
    scoped: false,
    endpoints: [
      { method: "GET", path: "/api/todos", note: "The whole list." },
      { method: "POST", path: "/api/todos", note: "Add a task." },
      {
        method: "POST",
        path: "/api/todos/toggle",
        note: "Mark done or not done.",
      },
      {
        method: "POST",
        path: "/api/todos/edit",
        note: "Change a task's text.",
      },
      {
        method: "POST",
        path: "/api/todos/priority",
        note: "Set low, medium, or high.",
      },
      { method: "POST", path: "/api/todos/delete", note: "Remove a task." },
      {
        method: "POST",
        path: "/api/todos/ship",
        note: "Hand a task to the assistant. Needs a project — the agent edits files.",
      },
    ],
  },
  {
    name: "Watch",
    scoped: true,
    endpoints: [
      {
        method: "GET",
        path: "/api/watch/sessions",
        note: "Every session the daemon owns.",
      },
      {
        method: "POST",
        path: "/api/watch/sessions",
        note: "Start a command under a new session.",
      },
      {
        method: "GET",
        path: "/api/watch/sessions/{id}",
        note: "A snapshot: recent lines, bookmarks, triggers.",
      },
      {
        method: "GET",
        path: "/api/watch/sessions/{id}/stream",
        note: "SSE. A frame per batch of lines, and on exit.",
      },
      {
        method: "GET",
        path: "/api/watch/sessions/{id}/search",
        note: "Search the full buffer: q, mode=any|all, regex.",
      },
      {
        method: "GET",
        path: "/api/watch/sessions/{id}/export",
        note: "The whole session as a text transcript, as a download. ?timestamps=true.",
      },
      {
        method: "POST",
        path: "/api/watch/sessions/{id}/stop",
        note: "Stop the process, keep the output.",
      },
      {
        method: "DELETE",
        path: "/api/watch/sessions/{id}",
        note: "Discard the session and its output.",
      },
      {
        method: "POST",
        path: "/api/watch/sessions/{id}/bookmarks",
        note: "Pin a line. /bookmarks/delete removes one.",
      },
      {
        method: "POST",
        path: "/api/watch/sessions/{id}/triggers",
        note: "Watch for a pattern. /triggers/delete removes one.",
      },
      {
        method: "POST",
        path: "/api/watch/sessions/{id}/tags",
        note: "Replace a session's tags: { tags: [...] }. Kept with the session. GET /api/watch/sessions?tag= lists only sessions carrying one; GET /api/watch/tags lists every tag in use.",
      },
      {
        method: "GET",
        path: "/api/watch/triage",
        note: "Compare two sessions: a, b, threshold (0–1), ignore (regex). Groups lines by shape into only_a, only_b, similar and common.",
      },
    ],
  },
  {
    name: "Workspace",
    scoped: true,
    endpoints: [
      {
        method: "GET",
        path: "/api/workspace",
        note: "The catalogue: members, their workflows, the toolchain.",
      },
      {
        method: "GET",
        path: "/api/workspace/graph",
        note: "One workflow compiled across packages. Takes workflow=.",
      },
      {
        method: "GET",
        path: "/api/workspace/declared",
        note: "What the workflow files declare, for the graph editor. Takes project= and units= (member:workflow, comma-separated, or * for every workflow).",
      },
      {
        method: "GET",
        path: "/api/workspace/env-drift",
        note: "Which .env variables changed since ciabatta last ran here. A peek: it never acknowledges the drift.",
      },
    ],
  },
  {
    name: "Run",
    scoped: true,
    endpoints: [
      {
        method: "GET",
        path: "/api/run/workflows",
        note: "Workflow names this project can run.",
      },
      {
        method: "POST",
        path: "/api/run/preflight",
        note: "What a start would need, without starting it.",
      },
      {
        method: "GET",
        path: "/api/run/runs",
        note: "Runs the daemon owns. ?project= narrows it to one checkout's.",
      },
      {
        method: "POST",
        path: "/api/run/runs",
        note: "Start a workflow (workflow, or workflows: [], plus filter: [], args: [] for custom arguments, env_profile). 422 lists missing_env.",
      },
      {
        method: "GET",
        path: "/api/run/env-profiles",
        note: "The env profiles this project has — every .ciabatta/.env.<name>, grouped by name.",
      },
      {
        method: "GET",
        path: "/api/run/runs/{id}",
        note: "Current state of every step, including each step's cache report.",
      },
      {
        method: "GET",
        path: "/api/run/runs/{id}/stream",
        note: "SSE. Step transitions and log lines as they happen.",
      },
      {
        method: "POST",
        path: "/api/run/runs/{id}/choose",
        note: "Answer a step that is waiting on a decision.",
      },
      {
        method: "POST",
        path: "/api/run/runs/{id}/input",
        note: "Answer a step's `ciabatta input` question: { id, value }.",
      },
      {
        method: "POST",
        path: "/api/run/runs/{id}/rerun",
        note: "Start a finished run again: { env?, from_failed? }. With from_failed, the steps that passed are carried over.",
      },
      {
        method: "POST",
        path: "/api/run/runs/{id}/tags",
        note: "Replace a run's tags: { tags: [...] }. Kept with the run. GET /api/run/runs?tag= lists only runs carrying one; GET /api/run/tags lists every tag in use.",
      },
      {
        method: "GET",
        path: "/api/run/inputs",
        note: "Every `ciabatta input` question waiting on an answer, across all runs.",
      },
    ],
  },
  {
    name: "Analyze",
    scoped: true,
    endpoints: [
      {
        method: "GET",
        path: "/api/analyze/graph",
        note: "The last scan's dependency graph.",
      },
      {
        method: "POST",
        path: "/api/analyze/scans",
        note: "Start a fresh scan.",
      },
      {
        method: "GET",
        path: "/api/analyze/status",
        note: "Whether a scan is in flight for this project.",
      },
    ],
  },
  {
    name: "AI",
    scoped: true,
    endpoints: [
      {
        method: "GET",
        path: "/api/ai/graph",
        note: "The mind map: architectures, files, pending proposals.",
      },
      {
        method: "GET",
        path: "/api/ai/jobs",
        note: "Background assistant jobs and their output.",
      },
      {
        method: "POST",
        path: "/api/ai/ask",
        note: "Ask a question. Serialized per project.",
      },
      {
        method: "POST",
        path: "/api/ai/ship",
        note: "Queue a task as a background job.",
      },
      {
        method: "POST",
        path: "/api/ai/confirm",
        note: "Accept or reject one tag proposal.",
      },
      {
        method: "POST",
        path: "/api/ai/confirm-all",
        note: "Accept or reject every pending proposal.",
      },
      {
        method: "POST",
        path: "/api/ai/prune",
        note: "Forget a file or an architecture.",
      },
      {
        method: "POST",
        path: "/api/ai/feedback",
        note: "Tell the assistant it got something wrong.",
      },
    ],
  },
];

const METHOD_COLOR = {
  GET: "default",
  POST: "primary",
  DELETE: "error",
} as const;

function EndpointTable() {
  return (
    <Box sx={{ overflowX: "auto" }}>
      <Table size="small" sx={{ minWidth: 620 }}>
        <TableHead>
          <TableRow>
            <TableCell sx={{ width: 90 }}>Method</TableCell>
            <TableCell>Path</TableCell>
            <TableCell>What it does</TableCell>
          </TableRow>
        </TableHead>
        <TableBody>
          {ENDPOINTS.map((group) => (
            <Fragment key={group.name}>
              <TableRow>
                <TableCell colSpan={3} sx={{ borderBottom: 0, pt: 2.5 }}>
                  <Stack direction="row" spacing={1} alignItems="center">
                    <Typography variant="h3">{group.name}</Typography>
                    {group.scoped && (
                      <Chip
                        size="small"
                        variant="outlined"
                        label="project-scoped"
                      />
                    )}
                  </Stack>
                </TableCell>
              </TableRow>
              {group.endpoints.map((endpoint) => (
                <TableRow key={`${endpoint.method} ${endpoint.path}`} hover>
                  <TableCell>
                    <Chip
                      size="small"
                      variant="outlined"
                      color={METHOD_COLOR[endpoint.method]}
                      label={endpoint.method}
                    />
                  </TableCell>
                  <TableCell sx={{ fontFamily: monoFontStack, fontSize: 13 }}>
                    {endpoint.path}
                  </TableCell>
                  <TableCell>
                    <Typography variant="body2" color="text.secondary">
                      {endpoint.note}
                    </Typography>
                  </TableCell>
                </TableRow>
              ))}
            </Fragment>
          ))}
        </TableBody>
      </Table>
    </Box>
  );
}

// ─── The command reference ──────────────────────────────────────────────────

interface Command {
  /** How you'd type it, with its most useful arguments. */
  usage: string;
  /** What it does, in one line. */
  note: string;
  /** The flags worth knowing about, as (flag, meaning). */
  flags?: [string, string][];
}

interface CommandGroup {
  name: string;
  blurb: string;
  commands: Command[];
}

/**
 * What ciabatta can run, from the app.
 *
 * You are usually reading this page *because* you are in the browser and the
 * thing you want to do next happens in a terminal — so the reference has to be
 * here, not only in `--help`. Kept to what a command is for and the flags that
 * change what it does; `ciabatta <command> --help` is still the exhaustive list.
 */
const COMMANDS: CommandGroup[] = [
  {
    name: "Running a workflow",
    blurb:
      "There is one thing to run, so there is nearly one command to run it. A workflow is a named DAG of steps; every package that declares that name joins in, and the whole thing compiles to a single graph.",
    commands: [
      {
        usage: "ciabatta <WORKFLOW> [ALSO…]",
        note: "Any name that isn't one of ciabatta's own commands is a workflow: `ciabatta build`, `ciabatta test`. Naming several folds them into one graph, so a dependency both of them need runs once.",
        flags: [
          ["-f, --filter TERM", "Run only the steps this selects. Repeatable."],
          [
            "--only MEMBER",
            "Start from these sub-workspaces; their dependencies still come along.",
          ],
          ["--solo", "Don't follow dependencies into other sub-workspaces."],
          ["--graph", "Print the resolved graph and run nothing."],
          ["--dry-run", "Walk every step, executing none of them."],
          [
            "--force",
            "Ignore the cache and run every step. Results are still stored, so the next run reuses them. CIABATTA_FORCE=true in the run's environment does the same, and an env file can set it: a .ciabatta/.env.prod that says so makes every prod build a fresh one.",
          ],
          [
            "--from-failed",
            "Carry on from where this workflow's last run failed: what passed isn't run again; the failed step and everything after it are. Also works with --gui. See Run again, below.",
          ],
          [
            "--fetch-only",
            "Run only the graph's registry pulls, into this machine's pull cache: no build steps, no pushes, working tree untouched. For before you go off the network. See Pulling from Nexus.",
          ],
          [
            "--prefetch",
            "Add a prefetch node to the front of the graph that fetches every registry pull before any other step starts. workspace.prefetch: true makes it the default.",
          ],
          [
            "--no-prefetch",
            "Leave the prefetch node out, even though workspace.prefetch: true asks for it.",
          ],
          [
            "--offload",
            "Run it on an oven executor instead of here, through the remote cache: at this commit, with these flags, its log streamed back and its outputs in offloaded/<job>/. See Offload a run to another machine.",
          ],
          [
            "--offload-to EXECUTOR",
            "Offload to the executor of this name rather than the first free one.",
          ],
          [
            "--offload-tag TAG",
            "Offload to an executor tagged TAG on the cache's Executors page. Repeatable or comma-separated: the executor needs every one.",
          ],
          [
            "--start-anyway",
            "Start now, even when the workspace already has as many runs going as workspace.max_concurrent_runs allows. The run takes no slot. Also works with --gui.",
          ],
          [
            "--respawn",
            "Keep the run going and restart what changes: a step whose cache.inputs change is restarted (cut short if it's running), and so is everything after it; a background task is restarted in place. The run stays up, watching, until it's stopped. Also works with --gui. See Restart what changes, under Run it, and watch it run.",
          ],
          [
            "-j, --jobs N",
            "How many steps may run at once. Defaults to CIABATTA_JOBS, then the CPU count, against which idle steps (a dev server that is up) do not count; -j 1 runs them one at a time. Also works with --gui.",
          ],
          [
            "--env-profile NAME",
            "Copy each workspace's .ciabatta/.env.NAME into its .env first (backing up a hand-written .env). Also spelled --env_profile.",
          ],
          ["-e KEY=VALUE", "Set a variable for every step. Beats .env and CI."],
          [
            "... ARGS",
            "Everything after a bare ... is the workflow's: --name=value, --name value, --flag or name=value, each becoming the variable $<NAME>.",
          ],
          [
            "--viz MODE",
            "How to show the run: terminal, tui or gui. Defaults to CIABATTA_VIZ, then terminal.",
          ],
          ["--gui", "Watch it live in this app. Same as --viz gui."],
          ["--tui", "Watch it in the terminal UI. Same as --viz tui."],
          [
            "--no-tui",
            "Print plain progress, whatever CIABATTA_VIZ says. Same as --viz terminal.",
          ],
          [
            "--diagnostics",
            "Once the run is over, say where the time went: compiling the graph, deciding what to reuse, waiting on steps, storing results.",
          ],
          [
            "--authoritative",
            "Run each step against only the files it declared — the way to find an incomplete inputs list.",
          ],
        ],
      },
      {
        usage:
          "ciabatta build --env-profile staging ... --target=arm64 --verbose",
        note: "A run under the staging profile, with two custom arguments its steps read as $TARGET and $VERBOSE. The arguments are listed apart, in yellow, before the run starts.",
      },
      {
        usage:
          "ciabatta env show [WORKFLOW] [-e KEY=VALUE] [--env-profile NAME] [--json]",
        note: 'Every variable a run would resolve, as if it were about to start — its value, where it came from, and which steps read it — and nothing run. Takes the run\'s own -e, --env-profile, --local, --release, --only, --filter and arguments after `...`, so it answers "what would this command see?". With no workflow, the .env search from here on its own. Secrets are masked.',
      },
      {
        usage: "ciabatta env list",
        note: "The env profiles this workspace has — every .env.<name>, with how many variables each sets and where its files are — and the default .env files they overlay.",
      },
      {
        usage: 'value=$(ciabatta input "PROMPT" [--env VAR] [--default VALUE])',
        note: 'From inside a step: ask whoever is watching the run for a value, and print the answer to stdout. A terminal run prompts with a countdown; a --gui or daemon run shows a dialog in this app, whose Cancel stops the run. Alias: `ciabatta read`. See "Ask for a value mid-run".',
        flags: [
          [
            "-d, --details TEXT",
            "Longer text shown with the question — what the value is for, where to find it.",
          ],
          [
            "-e, --env VAR",
            "Answer with this variable's value, without asking, when it's set and not empty.",
          ],
          [
            "--default VALUE",
            "The answer for an empty reply, a timeout, or a run nobody can answer.",
          ],
          ["-s, --secret", "Mask the answer as it's typed and in the logs."],
          [
            "--enter",
            "Wait for a go-ahead, not a value: Enter in a terminal, a Continue button here. Prints nothing; carries on when it times out or nobody can be asked.",
          ],
          [
            "--yes-no",
            "A yes-or-no question: Yes/No buttons here, [y/n] in a terminal. Always prints y or n, whatever was typed (yes, Y, true…). --default and --env take y/n too. Alias: --confirm.",
          ],
          [
            "-t, --timeout DURATION",
            "How long to wait, overriding workspace.input_timeout. 0 waits forever.",
          ],
        ],
      },
      {
        usage: "ciabatta workflow build",
        note: "The same thing, spelled out. Use this longer form when a workflow's name collides with one of ciabatta's commands — a workflow called `list` or `watch` needs it. Alias: `ciabatta wf`.",
      },
      {
        usage: "ciabatta dry-run build --diff",
        note: "What a run would reuse and what it would rebuild, without running it. For a rebuild it names what changed: which input files (with the lines), which variables, which upstream steps.",
      },
    ],
  },
  {
    name: "Seeing what exists, and why",
    blurb:
      "The questions a monorepo usually can't answer: what is there to run, who owns it, and why did that rebuild.",
    commands: [
      {
        usage: "ciabatta list",
        note: "Every sub-workspace, its workflows, their owners and what they need.",
        flags: [
          [
            "-s TERM",
            "Search names, descriptions, owners, tags, and the commands steps run.",
          ],
          ["-v", "Also list every step inside each workflow."],
        ],
      },
      {
        usage: "ciabatta why api:build",
        note: "Everything one target is defined by: the file it's declared in, the directory it runs in, what it needs, the files it reads and writes, the variables it keys on, the commands it runs, and what the cache would do with all of that.",
        flags: [
          [
            "-a, --all",
            "Name every input file instead of counting them — how you find the one that shouldn't be there.",
          ],
          ["--json", "The same answer, for a script."],
        ],
      },
      {
        usage: "ciabatta build --graph",
        note: "The resolved graph in wave order, and per step what it does, who owns it, what it waits for and what waits on it. Honours --filter.",
      },
      {
        usage: "ciabatta config show | reference",
        note: "The resolved configuration, and the full config file schema.",
      },
    ],
  },
  {
    name: "Starting a project",
    blurb: "Opting a repo, or one package in it, into ciabatta.",
    commands: [
      {
        usage: "ciabatta init --example",
        note: "Generate a complete worked monorepo to learn from: four sub-workspaces that genuinely depend on each other, workflows spanning them, scripts, tags, timeouts, a recovery node, and a README explaining every part. Every step runs, so it works on a bare machine.",
        flags: [
          ["--into DIR", "Where to write it. Defaults to ./ciabatta-example."],
          [
            "--nexus",
            "Add a registry and a release workflow that publishes as a graph step.",
          ],
          ["--docker", "Add a Dockerfile and a deploy workflow."],
          ["--all", "Include everything optional."],
        ],
      },
      {
        usage: "ciabatta init --lib",
        note: "Opt the current directory in as a sub-workspace: a `workspace:` identity plus a starter workflow. Prompts for a description and an owner, on purpose.",
        flags: [
          [
            "--depends-on MEMBER",
            'Declare a dependency: "other" or "other:workflow".',
          ],
          [
            "--workflow NAME",
            "Name of the starter workflow. Defaults to build.",
          ],
        ],
      },
      {
        usage: "ciabatta init",
        note: "A publishing-only config in the current directory — registries, no workspace identity.",
      },
      {
        usage: "ciabatta convert --script scripts/build.sh",
        note: "Read an existing script, work out what it needs and what it produces, and write it into .ciabatta/ as a workflow so it can join the graph like everything else.",
      },
      { usage: "ciabatta configure", note: "Set up registries interactively." },
      {
        usage: "ciabatta register",
        note: "Tell the daemon this checkout exists, so it appears in the project switcher. Every web-facing command does this for the directory it ran in — this is for a checkout nothing has been run in yet.",
        flags: [
          ["--path DIR", "Register that directory instead of the current one."],
          ["--quiet", "Print just the project id, for a script."],
        ],
      },
    ],
  },
  {
    name: "The cache",
    blurb:
      "Caching is off until a workspace opts in: a cache that turns itself on is a cache that will one day serve a stale artifact nobody asked it to keep.",
    commands: [
      {
        usage: "ciabatta cache init [WORKFLOW]",
        note: "Look at what is actually in the directory and write a `cache:` section into the workflow's file proposing its inputs and outputs — with the paths already rooted correctly.",
        flags: [
          [
            "--remote <URL>",
            "Point the whole project at a remote cache. It goes in the root `ciabatta.yaml` — one server for every workflow and sub-workspace — so on its own it needs no workflow named, and it works from inside any package. An existing remote is only replaced with --force.",
          ],
          ["--enable", "Turn the workflow's section on straight away."],
          ["--force", "Replace an existing `cache:` section or remote."],
        ],
      },
      {
        usage: "ciabatta cache status",
        note: "What the local cache is holding, and what it has saved.",
      },
      {
        usage: "ciabatta cache prune | clean",
        note: "Apply a retention policy, or empty the store for this project.",
        flags: [
          [
            "clean --pulls",
            "Empty the machine-wide pull cache instead — the last copy of everything a registry pull fetched, shared by every project. This project's build cache is left alone.",
          ],
          ["clean --yes", "Skip the confirmation prompt."],
        ],
      },
      {
        usage:
          "ciabatta remote-cache <init|start|login|logout|status|add-user>",
        note: "Run a shared cache for the team, or log this machine in to one (`logout [URL]` forgets the session again, or every session with no URL). `status` reports when it was last used and saved to, and what is worth fixing. See the remote cache section.",
        flags: [
          [
            "init --tls",
            "Serve HTTPS: generate a self-signed certificate under tls/ and point the config at it.",
          ],
          [
            "init --tls-host HOST",
            "Another name clients reach the server by, added to that certificate. Repeatable.",
          ],
          [
            "login --ca-cert FILE",
            "Trust this certificate for the server (the one init --tls wrote, or your CA's). Remembered; CI can set CIABATTA_REMOTE_CA instead.",
          ],
          [
            "login --no-tls-verify",
            "Don't verify the certificate at all. Prefer --ca-cert.",
          ],
        ],
      },
    ],
  },
  {
    name: "Offloading",
    blurb:
      "Running a workflow on another machine through the remote cache. One machine runs an executor; everyone else adds --offload. See Offload a run to another machine.",
    commands: [
      {
        usage: "ciabatta executor start",
        note: "Run workflows for other machines: announce this one on the network, print its address and pairing code, and take jobs from the cache it is paired with, one at a time.",
        flags: [
          [
            "--name NAME",
            "What the cache calls it. Defaults to the host name.",
          ],
          [
            "--allow-repo URL",
            "Only build repositories whose URL matches. Repeatable; globs allowed.",
          ],
          [
            "--dir DIR",
            "Keep its identity and pairing here rather than ~/.ciabatta/oven.",
          ],
          [
            "--work-dir DIR",
            "Where repositories and job checkouts go, if not <dir>/work.",
          ],
          ["--port PORT", "The port it pairs on. Defaults to 8381."],
          [
            "--no-mdns",
            "Don't announce it on the network; add it on the cache by address.",
          ],
          ["--unpair", "Forget its cache and wait to be paired again."],
          ["--insecure", "Don't verify the cache's TLS certificate."],
          [
            "--no-login-env",
            "Run jobs with its own environment, not its user's login shell's.",
          ],
          [
            "--fresh-checkouts",
            "Clone every job afresh and delete it after, instead of keeping a warm checkout per repository.",
          ],
        ],
      },
      {
        usage: "ciabatta executor <list|status|stop|remove> [NAME]",
        note: "The executors the remote cache manages: list what's online and what each is doing, show one's job and when it was last online, cancel the job it's running, or unpair it.",
        flags: [["list --all", "Offline executors too."]],
      },
      {
        usage: "ciabatta secrets <list|set|rm|use>",
        note: 'The project\'s secrets, kept by the remote cache in groups (dev, prod, …): list their names, set or remove one, or put a group into this terminal with eval "$(ciabatta secrets use dev)". See Secrets.',
        flags: [
          [
            "use --shell SHELL",
            "sh, fish, powershell, or github ($GITHUB_ENV). Defaults to github inside GitHub Actions.",
          ],
        ],
      },
      {
        usage: "ciabatta offload <list|logs|fetch|cancel>",
        note: "Look after offloaded jobs: list this project's recent ones, follow one's log, download its outputs again, or stop it.",
        flags: [["list --all", "Every project's jobs, not only this one's."]],
      },
    ],
  },
  {
    name: "Publishing",
    blurb:
      "Publishing is a step, not a command. A step with kind: push moves an artifact to a registry; it sits on the graph, declares what it needs, and so cannot run before the artifact exists.",
    commands: [
      {
        usage: "ciabatta release --filter kind:push",
        note: "Run only the transfer steps of a workflow, skipping the builds that feed them.",
        flags: [
          ["--dry-run", "Show what would move, and where, without moving it."],
          ["--local", "Resolve CIABATTA_* from local git rather than CI."],
        ],
      },
      {
        usage: "ciabatta source",
        note: 'Print the resolved CIABATTA_* variables as shell exports: eval "$(ciabatta source)".',
      },
    ],
  },
  {
    name: "Watching and inspecting",
    blurb: "Long-running commands, and what the codebase is made of.",
    commands: [
      {
        usage: "ciabatta watch <command>",
        note: "Run a command and stream its logs into this app. The daemon owns it, so Ctrl-C detaches rather than kills.",
        flags: [
          [
            "-t PHRASE",
            "Notify when an output line contains this. Repeatable.",
          ],
          ["--list", "List the sessions the daemon is running."],
          ["--attach ID", "Follow an existing session by id."],
          ["--stop ID", "Actually stop one."],
          [
            "--triage [A B]",
            "Open Triage on two sessions: the lines only one of them printed, matched by shape so timestamps and ids don't count. With no ids, it starts on the newest two.",
          ],
          [
            "--env-profile NAME",
            "Elect this env profile first, as a run's --env-profile does. Without it the watch uses the active profile, and the env files from the workspace you're in up to the root.",
          ],
        ],
      },
      {
        usage: "ciabatta analyze",
        note: "Scan the codebase's dependency graph and serve it here.",
        flags: [
          [
            "--check-vulns",
            "Also query the OSV database for known vulnerabilities.",
          ],
        ],
      },
      { usage: "ciabatta tui", note: "The terminal registry browser." },
      {
        usage: "ciabatta todo [TASK]",
        note: "Your task list. With text, adds it and exits.",
      },
    ],
  },
  {
    name: "The assistant and the daemon",
    blurb: "",
    commands: [
      {
        usage: "ciabatta ai",
        note: "Chat with an assistant that learns this codebase, with the live architecture map here.",
        flags: [
          ["ask <question>", "One-shot question, plain output."],
          [
            "ship <task>",
            "Hand a task to the agent to complete in the background.",
          ],
          [
            "burn-in",
            "Traverse the codebase and build the whole mind map in one pass.",
          ],
          [
            "report [DAYS]",
            "Summarize what changed recently. --pdf to save it.",
          ],
        ],
      },
      {
        usage: "ciabatta daemon <status|stop|restart|logs>",
        note: "Inspect or restart the background daemon serving this app. You rarely need it — any command with a web view starts it.",
      },
      {
        usage: "ciabatta self update",
        note: 'Update this binary from the remote cache serving it. If its directory needs sudo, see "Handing out ciabatta itself" under Remote cache.',
      },
      {
        usage: "ciabatta self reset",
        note: 'Stop everything ciabatta has running on this machine and free every run slot: stops the daemon (and the runs and watch sessions it keeps), kills each run still holding a slot along with what it started, and clears ~/.ciabatta/run-slots. For a run stuck "waiting for a run slot" that nothing should be holding. See "Limit how many runs go at once".',
      },
      {
        usage: "ciabatta python <wheel|install>",
        note: 'The Python library for ciabatta input, carried in this binary: `wheel --out DIR` writes ciabatta_py-<version>-py3-none-any.whl (the ciabatta-py distribution), `install [--python PY] [-- PIP_ARGS]` pip-installs it. See "Ask for a value mid-run".',
      },
      {
        usage: "ciabatta remote-cache upload <BINARY> [--apply]",
        note: "Send a remote cache a new ciabatta to hand out (and with --apply, to run itself, restarting in place). Needs an admin login and the cache's update password. --platform and --version for another OS's build.",
      },
      {
        usage: "ciabatta self graph [--no-open] [--json]",
        note: 'Find dangling processes. Prints every workflow nothing connects to (nothing needs it, it needs nothing, and no other package shares its name) and every loose step (its workflow orders the others, not it), then opens the Whole graph page with every workflow drawn together, to connect them or decide they can go. --no-open just prints the URL; --json prints the report alone. See "Find what dangles".',
      },
      {
        usage: "ciabatta self lint",
        note: "Compile every workflow in the workspace, as a run would, and list each broken one under the file to fix: a config that won't parse, a needs / depends_on / on_error naming something that doesn't exist, a dependency cycle, a push to an undefined registry. Exits non-zero on any; --json for CI.",
      },
    ],
  },
];

function CommandReference() {
  return (
    <Box sx={{ my: 2 }}>
      {COMMANDS.map((group) => (
        <Box key={group.name} sx={{ mb: 3 }}>
          <SubHeading>{group.name}</SubHeading>
          {group.blurb && <P>{group.blurb}</P>}
          <Stack spacing={1.5} sx={{ maxWidth: "78ch" }}>
            {group.commands.map((command) => (
              <Box
                key={command.usage}
                sx={{
                  border: 1,
                  borderColor: "divider",
                  borderRadius: 1,
                  p: 1.5,
                  bgcolor: "background.paper",
                }}
              >
                <Typography
                  sx={{
                    fontFamily: monoFontStack,
                    fontSize: 13.5,
                    fontWeight: 600,
                    mb: 0.5,
                  }}
                >
                  {command.usage}
                </Typography>
                <Typography variant="body2" sx={{ lineHeight: 1.7 }}>
                  {command.note}
                </Typography>
                {command.flags && (
                  <Box
                    sx={{
                      mt: 1,
                      display: "grid",
                      gridTemplateColumns: "auto 1fr",
                      gap: 0.75,
                    }}
                  >
                    {command.flags.map(([flag, meaning]) => (
                      <Fragment key={flag}>
                        <Typography
                          sx={{
                            fontFamily: monoFontStack,
                            fontSize: 12.5,
                            color: "text.secondary",
                            whiteSpace: "nowrap",
                          }}
                        >
                          {flag}
                        </Typography>
                        <Typography
                          variant="caption"
                          color="text.secondary"
                          sx={{ lineHeight: 1.6 }}
                        >
                          {meaning}
                        </Typography>
                      </Fragment>
                    ))}
                  </Box>
                )}
              </Box>
            ))}
          </Stack>
        </Box>
      ))}
    </Box>
  );
}

// ─── Editor setup ───────────────────────────────────────────────────────────

/**
 * The config schemas, as this daemon serves them.
 *
 * All three have to live in one directory: `ciabatta.schema.json` and
 * `workflow.schema.json` both `$ref` into `common.schema.json` by relative
 * path, so a copy of one without the others resolves to nothing.
 */
const SCHEMA_FILES = [
  {
    file: "ciabatta.schema.json",
    covers: ".ciabatta/ciabatta.yaml",
    what: "The package's identity, its registries, its toolchain and its cache.",
  },
  {
    file: "workflow.schema.json",
    covers: ".ciabatta/workflows/*.yaml",
    what: "A workflow and its steps — the file you write most often.",
  },
  {
    file: "common.schema.json",
    covers: "—",
    what: "Step and cache definitions the other two share. Needed by both; not referenced directly.",
  },
];

/** A labelled block of JSON or YAML with a button that copies it. */
function CopyBlock({ children, label }: { children: string; label: string }) {
  const [copied, setCopied] = useState(false);

  return (
    <Box sx={{ position: "relative", "&:hover .copy": { opacity: 1 } }}>
      <Pre>{children}</Pre>
      <Button
        className="copy"
        size="small"
        startIcon={copied ? <CheckIcon /> : <ContentCopyIcon />}
        onClick={() => {
          void navigator.clipboard.writeText(children).then(() => {
            setCopied(true);
            window.setTimeout(() => setCopied(false), 2000);
          });
        }}
        sx={{
          position: "absolute",
          top: 20,
          right: 8,
          opacity: 0,
          transition: "opacity 120ms",
          bgcolor: "background.paper",
        }}
      >
        {copied ? "Copied" : label}
      </Button>
    </Box>
  );
}

/** `104495` -> `102 KB`. Sizes here are always well under a megabyte. */
function kilobytes(bytes: number): string {
  return `${Math.round(bytes / 1024)} KB`;
}

const RELEASES_URL =
  "https://github.com/forsyth-creations/ciabatta/releases/latest";

/**
 * The VS Code extension, offered by the binary that is serving this page.
 *
 * Worth a component rather than a static link because the answer varies by
 * build. A release binary carries the `.vsix`; one built with a plain
 * `cargo build` does not, and pretending otherwise would hand someone a 404
 * where a button was promised. So ask, and say which situation you are in.
 */
function ExtensionDownloads() {
  const { data, isPending, isError } = useEditorExtensions();
  const vsix = data?.find((e) => e.file.endsWith(".vsix"));

  if (isPending) return null;

  if (isError || !vsix) {
    return (
      <Alert severity="info" sx={{ my: 2, maxWidth: "90ch" }}>
        This binary was built without <C>yarn package</C>, so it carries no
        extension to hand you. Grab the <C>.vsix</C> from the{" "}
        <Box component="a" href={RELEASES_URL} target="_blank" rel="noreferrer">
          releases page
        </Box>
        , or build one from a checkout with <C>yarn package</C>.
      </Alert>
    );
  }

  return (
    <Box sx={{ my: 2 }}>
      <Button
        variant="contained"
        component="a"
        href={`/extensions/${vsix.file}`}
        download={vsix.file}
        startIcon={<DownloadIcon />}
      >
        {vsix.file}
      </Button>
      <Typography variant="caption" color="text.secondary" sx={{ ml: 1.5 }}>
        {kilobytes(vsix.bytes)} — built from the same commit as this binary
      </Typography>
    </Box>
  );
}

/**
 * The half of editor setup that has to know where it is running.
 *
 * The schema URLs go into somebody's editor settings, and they have to name
 * the port *this* daemon is on — which is knowable here and nowhere in a
 * static document. Hence a component rather than more prose: `origin` is read
 * at render time, so the block you copy is the block that works.
 */
function EditorSetup() {
  const origin =
    typeof window === "undefined"
      ? "http://oven.localhost"
      : window.location.origin;

  const served = `{
  "lsp": {
    "yaml-language-server": {
      "settings": {
        "yaml": {
          "schemas": {
            "${origin}/schemas/ciabatta.schema.json": [
              "**/.ciabatta/ciabatta.yaml"
            ],
            "${origin}/schemas/workflow.schema.json": [
              "**/.ciabatta/workflows/*.yaml"
            ]
          }
        }
      }
    }
  }
}`;

  const committed = `{
  "lsp": {
    "yaml-language-server": {
      "settings": {
        "yaml": {
          "schemas": {
            ".ciabatta/schemas/ciabatta.schema.json": [
              "**/.ciabatta/ciabatta.yaml"
            ],
            ".ciabatta/schemas/workflow.schema.json": [
              "**/.ciabatta/workflows/*.yaml"
            ]
          }
        }
      }
    }
  }
}`;

  return (
    <>
      <SubHeading>Two halves</SubHeading>
      <P>
        Editor support is two independent pieces, and it is worth knowing which
        one you are missing when something doesn&apos;t work.
      </P>
      <Bullets
        items={[
          <>
            <strong>The JSON Schemas</strong> describe the <em>shape</em> of the
            files: every field, what it takes, what it is for. That is where
            field-name completion, hover documentation and &ldquo;unknown
            field&rdquo; errors come from. Plain JSON Schema, no binary needed,
            works in any editor with YAML support.
          </>,
          <>
            <strong>
              <C>ciabatta lsp</C>
            </strong>{" "}
            is a language server, and a subcommand of the CLI you already have.
            It knows what a schema cannot: which sub-workspaces <em>this</em>{" "}
            monorepo contains, which workflows they define, which tools the
            root&apos;s <C>toolchain:</C> can install. That is what completes a{" "}
            <C>needs:</C> and warns when one points at nothing.
          </>,
        ]}
      />
      <P>
        A <C>needs:</C> on a step names steps in the same file; a <C>needs:</C>{" "}
        on the workflow names other packages&apos; workflows. Same word,
        different vocabulary — the server keeps them straight, and flags{" "}
        <C>protos</C> when you meant <C>proto</C>.
      </P>

      <SubHeading>VS Code</SubHeading>
      <P>
        The extension isn&apos;t on the Marketplace, so this daemon serves it.
        Download it and either drag the file onto the Extensions panel, or run{" "}
        <strong>Extensions: Install from VSIX…</strong> from the command
        palette.
      </P>
      <ExtensionDownloads />
      <P>
        It depends on Red Hat&apos;s YAML extension, which VS Code installs
        alongside it, and it carries its own copy of the schemas — so that half
        needs no CLI at all. For the repository-aware half, put the binary on
        your PATH:
      </P>
      <Pre>{`cargo install ciabatta`}</Pre>
      <P>
        That is all. Without the binary you still get every field and its
        documentation, and nothing complains. To run a build of your own
        instead, point <C>ciabatta.server.path</C> at it and use{" "}
        <strong>Ciabatta: Restart Language Server</strong>.
      </P>
      <P>
        Building it from a checkout: <C>yarn install</C>, then{" "}
        <C>yarn workspace ciabatta-vscode build</C>, then F5 with{" "}
        <C>editors/vscode</C> open.
      </P>

      <SubHeading>Zed</SubHeading>
      <P>
        Zed extensions launch language servers rather than shipping them, so
        install the CLI first — it is the same binary that runs your builds,
        which is what keeps completions agreeing with <C>ciabatta build</C>:
      </P>
      <Pre>{`cargo install ciabatta`}</Pre>
      <P>
        Then install the extension: <strong>zed: install dev extension</strong>{" "}
        and pick <C>editors/zed</C> from a ciabatta checkout.
      </P>
      <P>
        The schemas need one settings block, because Zed has no equivalent of
        the contribution point VS Code uses. Put either of these in your
        project&apos;s <C>.zed/settings.json</C>.
      </P>
      <P>
        <strong>Served by this daemon</strong> — nothing to download, but the
        schemas resolve only while it is running:
      </P>
      <CopyBlock label="Copy">{served}</CopyBlock>
      <P>
        <strong>Committed to the repo</strong> — works offline, on a
        colleague&apos;s machine, and in CI. Download the files below into{" "}
        <C>.ciabatta/schemas/</C> and commit them:
      </P>
      <CopyBlock label="Copy">{committed}</CopyBlock>

      <SubHeading>Downloads</SubHeading>
      <P>
        The schemas this binary carries. Save <strong>all three</strong> into
        one directory: the first two reference the third by relative path, and
        separated they resolve to nothing.
      </P>
      <Table size="small" sx={{ mb: 2, maxWidth: "90ch" }}>
        <TableHead>
          <TableRow>
            <TableCell>File</TableCell>
            <TableCell>Validates</TableCell>
            <TableCell>What it covers</TableCell>
            <TableCell align="right">&nbsp;</TableCell>
          </TableRow>
        </TableHead>
        <TableBody>
          {SCHEMA_FILES.map(({ file, covers, what }) => (
            <TableRow key={file}>
              <TableCell
                sx={{
                  fontFamily: monoFontStack,
                  fontSize: 13,
                  whiteSpace: "nowrap",
                }}
              >
                {file}
              </TableCell>
              <TableCell
                sx={{
                  fontFamily: monoFontStack,
                  fontSize: 13,
                  whiteSpace: "nowrap",
                }}
              >
                {covers}
              </TableCell>
              <TableCell>
                <Typography
                  variant="caption"
                  color="text.secondary"
                  sx={{ lineHeight: 1.6 }}
                >
                  {what}
                </Typography>
              </TableCell>
              <TableCell align="right">
                <Button
                  size="small"
                  component="a"
                  href={`/schemas/${file}`}
                  download={file}
                  startIcon={<DownloadIcon />}
                >
                  Download
                </Button>
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
      <P>
        They are served unauthenticated on purpose — the thing fetching them is
        a language server reading a URL out of a settings file, and a schema is
        a public description of a file format. Everything under <C>/api</C>{" "}
        still needs the token.
      </P>

      <SubHeading>Any other editor</SubHeading>
      <P>
        Nothing above is specific to those two. Point any JSON Schema-aware YAML
        tool at the same files, and any LSP client at <C>ciabatta lsp</C>, which
        speaks the protocol on stdio. The same schemas will validate a config in
        CI.
      </P>
    </>
  );
}

// ─── The LDAP settings table ────────────────────────────────────────────────

interface LdapSetting {
  name: string;
  required: "yes" | "one of" | "no";
  fallback: string;
  note: string;
}

/** Every field under `auth.ldap`, with the default the server applies. */
const LDAP_SETTINGS: LdapSetting[] = [
  {
    name: "url",
    required: "yes",
    fallback: "—",
    note: "ldaps://host:636. Plain ldap:// works and is for test directories only — a bind sends the password.",
  },
  {
    name: "bind_dn",
    required: "one of",
    fallback: "—",
    note: "A DN template containing {username}. Use when everyone lives under one branch. No search, so no service account.",
  },
  {
    name: "base_dn",
    required: "one of",
    fallback: "—",
    note: "Where to search for the user's DN instead. Use when people are spread across OUs.",
  },
  {
    name: "user_filter",
    required: "no",
    fallback: "(uid={username})",
    note: "The filter that finds them under base_dn. Active Directory usually wants (sAMAccountName={username}).",
  },
  {
    name: "search_dn",
    required: "no",
    fallback: "anonymous",
    note: "A service account to run that search as, when the directory refuses anonymous search.",
  },
  {
    name: "search_password_env",
    required: "no",
    fallback: "—",
    note: "The environment variable holding that account's password. Required if search_dn is set; never the password itself.",
  },
  {
    name: "required_group",
    required: "no",
    fallback: "anyone who binds",
    note: "Refuse anyone who isn't a member. Without it, every account in the directory can read the cache.",
  },
  {
    name: "write_groups",
    required: "no",
    fallback: "everyone may write",
    note: "Members of these may write; everyone else who gets in is read-only. An empty list means no restriction.",
  },
  {
    name: "group_attribute",
    required: "no",
    fallback: "memberOf",
    note: "The attribute on the user's entry listing their groups. Read after the bind, as the user.",
  },
  {
    name: "tls_verify",
    required: "no",
    fallback: "true",
    note: "Verify the directory's certificate. Leave it on outside a test server.",
  },
  {
    name: "timeout",
    required: "no",
    fallback: "10",
    note: "Seconds to wait on the directory before giving up.",
  },
];

function LdapSettingsTable() {
  return (
    <Box sx={{ overflowX: "auto" }}>
      <Table size="small" sx={{ minWidth: 680 }}>
        <TableHead>
          <TableRow>
            <TableCell sx={{ width: 200 }}>Setting</TableCell>
            <TableCell sx={{ width: 150 }}>Default</TableCell>
            <TableCell>What it does</TableCell>
          </TableRow>
        </TableHead>
        <TableBody>
          {LDAP_SETTINGS.map((setting) => (
            <TableRow key={setting.name} hover>
              <TableCell
                sx={{
                  fontFamily: monoFontStack,
                  fontSize: 13,
                  verticalAlign: "top",
                }}
              >
                <Stack spacing={0.5} alignItems="flex-start">
                  <span>{setting.name}</span>
                  {setting.required !== "no" && (
                    <Chip
                      size="small"
                      variant="outlined"
                      color={setting.required === "yes" ? "warning" : "default"}
                      label={
                        setting.required === "yes"
                          ? "required"
                          : "one of these two"
                      }
                    />
                  )}
                </Stack>
              </TableCell>
              <TableCell
                sx={{
                  fontFamily: monoFontStack,
                  fontSize: 13,
                  verticalAlign: "top",
                }}
              >
                {setting.fallback}
              </TableCell>
              <TableCell sx={{ verticalAlign: "top" }}>
                <Typography variant="body2" color="text.secondary">
                  {setting.note}
                </Typography>
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </Box>
  );
}

// ─── The sections ───────────────────────────────────────────────────────────

interface DocSection {
  id: string;
  title: string;
  body: ReactNode;
  /**
   * Which half of the page this belongs to: the walkthrough, or the reference
   * behind it.
   *
   * The page is a tutorial with a manual stapled to the back, and a flat
   * contents list of fifteen entries hid that — somebody landing here could not
   * tell "read this first" from "look this up when you need it".
   */
  group: "Start here" | "Reference";
}

const SECTIONS: DocSection[] = [
  {
    id: "inputs",
    group: "Start here",
    title: "Ciabatta cares about inputs",
    body: (
      <>
        <P>
          Everything else in this tool follows from one idea:{" "}
          <strong>a step is defined by what goes into it.</strong> Not by the
          command it runs — by the command <em>and</em> the files that command
          reads <em>and</em> the environment variables it reads <em>and</em>{" "}
          whatever had to happen first.
        </P>
        <P>
          Ciabatta calls those the three inputs of a step, and a step has
          exactly three:
        </P>
        <Bullets
          items={[
            <>
              <strong>Files</strong> — the sources it reads, declared as globs
              in <C>cache.inputs</C>. Change one and the step runs again.
            </>,
            <>
              <strong>Environment variables</strong> — the values it reads. Some
              decide <em>whether</em> it can run at all (<C>required_env</C>);
              others are set by value (<C>env</C>). Both are part of the cache
              key, so a build run with different variables is a different build.
            </>,
            <>
              <strong>The steps it needs</strong> — named in <C>needs</C>. If
              one of them produced something different, this step runs again
              too.
            </>,
          ]}
        />
        <P>
          Declare those and ciabatta can answer the questions a build system is
          actually asked: why did this rebuild, what will this run do before I
          start it, what does this step need that my machine doesn&apos;t have,
          and can we skip it. Leave them undeclared and it can&apos;t — and
          worse, a step that quietly reads a file nobody listed will one day be
          handed a stale result and nobody will notice for a week.
        </P>
        <Alert severity="info" sx={{ my: 2, maxWidth: "78ch" }}>
          This page is the walkthrough: set a project up, make a run depend on
          files, make it depend on variables, and write the workflow file that
          says so. Everything is a <a href="#commands">command you can copy</a>.
        </Alert>
        <P>
          The fastest way to see all of it working is to generate the worked
          example — four packages that really depend on each other, every step
          of which runs on a bare machine:
        </P>
        <Pre>{`ciabatta init --example        # writes ./ciabatta-example
cd ciabatta-example
ciabatta list                  # what exists, and who owns it
ciabatta build --graph         # the resolved graph, running nothing
ciabatta build                 # actually run it`}</Pre>
      </>
    ),
  },
  {
    id: "setup",
    group: "Start here",
    title: "Set a project up",
    body: (
      <>
        <P>
          A ciabatta project is a directory with a <C>.ciabatta/</C> in it. A
          monorepo is several of those, one per package, plus one at the root
          that owns the shared settings. Nothing else is required — no central
          manifest listing the packages, because the packages say who they are.
        </P>

        <SubHeading>1. Opt each package in</SubHeading>
        <P>
          Run this in each package. It writes the package&apos;s identity and a
          starter workflow, and asks for a description and an owner — on
          purpose, because those are what make <C>ciabatta list</C> worth
          reading six months later.
        </P>
        <Pre>{`cd packages/api
ciabatta init --lib --depends-on proto:generate`}</Pre>
        <P>
          Which leaves you with two files, and it is worth knowing which is
          which:
        </P>
        <Bullets
          items={[
            <>
              <C>.ciabatta/ciabatta.yaml</C> —{" "}
              <strong>who this package is.</strong> Its name, owner, tags, which
              packages it depends on, its <C>.env</C> file, and (at the root)
              the shared <C>toolchain:</C>, the registries, and the cache
              server.
            </>,
            <>
              <C>{".ciabatta/workflows/<name>.yaml"}</C> —{" "}
              <strong>what it can do.</strong> One file per workflow, and{" "}
              <em>the filename is the workflow&apos;s name</em>:{" "}
              <C>build.yaml</C> is what <C>ciabatta build</C> runs.
            </>,
          ]}
        />
        <Pre>{`my-repo/
  .ciabatta/ciabatta.yaml              # the root: umbrella: true, toolchain, shared env
  packages/
    proto/.ciabatta/ciabatta.yaml      # workspace: name: proto
    proto/.ciabatta/workflows/generate.yaml
    api/.ciabatta/ciabatta.yaml        # workspace: depends_on: [proto:generate, common]
    api/.ciabatta/workflows/build.yaml
    api/.ciabatta/workflows/test.yaml`}</Pre>

        <SubHeading>2. Say what the package is</SubHeading>
        <Pre>{`# packages/api/.ciabatta/ciabatta.yaml
workspace:
  name: api
  description: The public REST/gRPC service
  owner: API Team
  tags: [backend, service]

  # Cross-package dependencies, declared once for every workflow here:
  # "<member>" means that member's workflow of the same name,
  # "<member>:<workflow>" means one specific workflow.
  depends_on: [proto:generate, common]

  # Tools every workflow here needs on PATH. Missing ones are reported before
  # anything runs, with the install command from the root's toolchain: section.
  requires: [sh, cargo]`}</Pre>
        <P>
          The root config is the same file with <C>umbrella: true</C>, which
          says &quot;this directory is not a package of its own&quot; — it is
          where the shared <C>toolchain:</C> hints and the variables every
          package inherits live.
        </P>

        <SubHeading>3. Write a workflow</SubHeading>
        <P>
          Steps declare order with <C>needs</C>, and the order in the file means
          nothing. This is a complete, working file:
        </P>
        <Pre>{`# packages/api/.ciabatta/workflows/build.yaml
description: Build the api binary
owner: API Team
requires: [sh]

steps:
  - name: compile
    description: Compile the service binary into dist/api
    run: cargo build --release
    tags: [slow]
    timeout: 10m

  - name: package
    description: Tar the binary up for publishing
    run: tar czf dist/api.tgz -C target/release api
    needs: [compile]`}</Pre>
        <P>
          Already got a shell script that does this?{" "}
          <C>ciabatta convert --script scripts/build.sh</C> reads it, works out
          what it needs and what it produces, and writes the workflow for you.
        </P>

        <SubHeading>4. Run it, and look at it</SubHeading>
        <Pre>{`ciabatta list                  # every package, workflow, owner and dependency
ciabatta build                 # run it across every package that defines build
ciabatta build --graph         # …or just show me the graph
ciabatta build --gui           # …or watch it in this app
ciabatta register              # make this checkout appear in the project switcher`}</Pre>
        <P>
          From here the two things worth declaring are the inputs: the{" "}
          <a href="#files">files</a> each step reads, and the{" "}
          <a href="#env">variables</a> it depends on.
        </P>
      </>
    ),
  },
  {
    id: "files",
    group: "Start here",
    title: "Make a run depend on files",
    body: (
      <>
        <P>
          A step that declares the files it reads can be skipped when none of
          them changed, and can explain itself when they did. That declaration
          is the <C>cache:</C> block, and it lives in the workflow file rather
          than in the package config — because the files a <C>build</C> reads
          are not the files a <C>test</C> reads.
        </P>
        <P>Let ciabatta propose it from what is actually in the directory:</P>
        <Pre>{`cd packages/api
ciabatta cache init build      # writes a cache: section into workflows/build.yaml`}</Pre>
        <Pre>{`# packages/api/.ciabatta/workflows/build.yaml
cache:
  enabled: true
  # Every path is relative to the WORKSPACE ROOT, not to this file — note the
  # packages/api/ on each one.
  inputs:  ["packages/api/src/**/*", "packages/api/Cargo.toml", "Cargo.lock"]
  outputs: ["packages/api/target/release/api"]
  exclude: ["packages/api/target"]   # the rest of target/ isn't a source either
  env:     [PROFILE]                 # optional: env + required_env already key it

steps:
  - name: compile
    run: cargo build --release`}</Pre>
        <P>
          Patterns are globs, and <C>**</C> means &quot;at any depth&quot;
          however it&apos;s written: <C>src/**/*.rs</C>, <C>src/**.rs</C> and{" "}
          <C>**.json</C> all work.
        </P>
        <Alert severity="warning" sx={{ my: 2, maxWidth: "78ch" }}>
          <strong>
            Paths are relative to the workspace root, wherever the block is
            written.
          </strong>{" "}
          One project is one cache, so one directory has to be what those paths
          mean. Getting the prefix wrong is the single most common mistake here,
          and <C>ciabatta why api:compile</C> is the fastest way to catch it —
          it prints what the globs actually matched.
        </Alert>

        <SubHeading>An output is never an input</SubHeading>
        <P>
          A file an <C>outputs</C> pattern covers is left out of the key even
          when <C>inputs</C> matches it — a build that hashed what it writes
          would change its own key every time it ran, and never be reused. The
          patterns decide rather than the files on disk, so the key is the same
          before the first build as after it. The overlap is still worth fixing,
          so the run log, <C>dry-run</C>, <C>why</C> and the step&apos;s panel
          on the <Link to="/run">Run page</Link> name the files. A step whose
          every input is also an output isn&apos;t cached at all: an empty key
          would hit forever.
        </P>

        <SubHeading>Steps that write nothing</SubHeading>
        <P>
          A step with no <C>outputs</C> is one the cache can&apos;t account for:
          it might have written anything, so it runs every time — and so does{" "}
          <strong>every step that needs it</strong>, because their keys
          can&apos;t see what it did. One <C>lint</C> at the root of a graph
          used to be enough to stop everything behind it from ever being reused.
          When a step genuinely writes nothing a later step reads — a test, a
          lint, a type check, a notification — say so:
        </P>
        <Pre>{`# packages/api/.ciabatta/workflows/lint.yaml
cache:
  enabled: true
  inputs: ["packages/api/src/**/*"]
  no_outputs: true      # skipped when its inputs are unchanged, and holds nothing back`}</Pre>
        <P>
          It is then reused like any other step on unchanged inputs, and the
          steps after it key on it normally. A step that writes files should
          list them in <C>outputs</C> instead, which does the same and also
          stores them.
        </P>

        <SubHeading>Then ask it what it thinks</SubHeading>
        <Pre>{`ciabatta why api:compile        # where it's declared, what it reads, what it writes
ciabatta why api:compile --all  # …naming every input file, in hash order
ciabatta dry-run build --diff   # what would rebuild, and which lines changed
ciabatta cache status           # what the local cache is holding, and what it saved`}</Pre>
        <P>
          The <Link to="/cache">Cache page</Link> is the same information with
          the diffs already expanded, and the <Link to="/run">Run page</Link>
          &apos;s <strong>Files</strong> toggle draws the file sets as nodes
          feeding the steps that read them — which is the graph the caching
          decision is actually made from.
        </P>

        <SubHeading>A glob that matches nothing</SubHeading>
        <P>
          Cache paths are relative to the <strong>workspace root</strong>, not
          the package — so <C>src/**</C> in <C>packages/api</C>&apos;s workflow
          names the root&apos;s <C>src</C>, which is usually nothing, and the
          step&apos;s key quietly covers no files. In cache inspect mode a step
          whose input glob matches nothing says so, with the fix when it can see
          one (<C>packages/api/src/**</C>), and a glob whose every match is then
          left out by <C>exclude</C> says that instead.
        </P>

        <SubHeading>Picking the files instead</SubHeading>
        <P>
          In cache inspect mode, a step&apos;s details have a{" "}
          <strong>Choose input &amp; output files…</strong> button: a tree of
          the whole checkout with an Inputs tab and an Outputs tab. Everything
          is listed, including what git ignores — <C>target/</C>, <C>dist/</C>,{" "}
          <C>node_modules/</C> — marked <strong>git-ignored</strong>, since that
          is where an output is usually picked from. (An ignored path ticked as
          an input is skipped when the workflow sets <C>gitignore: true</C>;
          read another step&apos;s build output the way below instead.) Tick
          files or folders — a folder means everything in it — and{" "}
          <strong>Save to the workflow file</strong> writes them into that
          workflow&apos;s <C>cache:</C> section, switching caching on if the
          section didn&apos;t say otherwise. Saving <em>sets</em> the lists:
          what is ticked when you press Save is the whole of the step&apos;s
          inputs and outputs, so unticking a path removes it from the file and
          an empty tab clears that list. Everything else in the section (
          <C>env</C>, <C>exclude</C>, …) and the rest of the file are kept. It
          writes YAML workflow files; a step that sets its own{" "}
          <C>cache.inputs</C> or <C>outputs</C> would override the
          workflow&apos;s, so the picker refuses and says to edit that step
          instead.
        </P>

        <SubHeading>Reading an earlier step&apos;s outputs</SubHeading>
        <P>
          The Inputs tab also lists the steps this one runs after, each with the
          outputs it declares. Tick one and its outputs become this
          workflow&apos;s inputs: saving writes <C>cache.inputs_from</C>, naming
          the step by its cache id, and a change to what that step wrote
          rebuilds this one. The outputs are looked up from its workflow file at
          every run, so editing them there carries through — nothing is copied.
        </P>
        <Pre>{`# packages/api/.ciabatta/workflows/build.yaml
cache:
  enabled: true
  inputs: [packages/api/src]
  inputs_from: [proto:build:generate]   # proto's outputs are inputs here`}</Pre>
        <P>
          A step is named <C>&lt;member&gt;:&lt;workflow&gt;:&lt;step&gt;</C>,
          or by the shorter <C>&lt;workflow&gt;:&lt;step&gt;</C> or{" "}
          <C>&lt;step&gt;</C> when only one step in the graph goes by it. It has
          to run first — something this workflow <C>needs</C>, directly or
          through its sub-workspace&apos;s <C>depends_on</C> — and declare{" "}
          <C>cache.outputs</C>; otherwise the run stops before starting and says
          which. Its outputs are read even under <C>gitignore: true</C>, because
          build output is usually ignored and naming the step is asking for it.
          Run with <C>--solo</C> and a named step that isn&apos;t part of the
          run is skipped.
        </P>
        <P>
          Long lists — what a step read, what it wrote, what moved since the
          last build — show the first five;{" "}
          <strong>… and N more — see files</strong> scrolls to the full file
          tree.
        </P>

        <SubHeading>Proving the list is complete</SubHeading>
        <P>
          An <C>inputs</C> list that is missing a file is worse than no list at
          all: the step gets a cache hit it didn&apos;t earn. There is a flag
          that finds those, by running each step against <em>only</em> what it
          declared: its inputs, and the outputs of the steps it <C>needs</C>.
        </P>
        <Pre>{`ciabatta build --authoritative`}</Pre>
        <P>
          A step that reads something it never declared can&apos;t find it there
          and fails now, with its sandbox left on disk to look at — instead of
          quietly being handed a stale result weeks later. Add{" "}
          <C>--sandbox-also node_modules</C> for the ambient state that
          genuinely isn&apos;t a source file.
        </P>
      </>
    ),
  },
  {
    id: "cargo",
    group: "Start here",
    title: "Rust builds: let Cargo name the files",
    body: (
      <>
        <P>
          A multi-crate workspace is where a hand-written <C>inputs</C> list
          goes wrong. Every crate a binary is built from has to be named, with
          its manifest, its <C>build.rs</C>, the lockfile and any{" "}
          <C>.cargo/config.toml</C> — and the list is stale the day somebody
          adds a path dependency. Stale in the quiet way: the new crate&apos;s
          sources aren&apos;t in the key, so changing them changes nothing, and
          yesterday&apos;s binary is served. Cargo already knows all of it, so
          ask Cargo:
        </P>
        <Pre>{`# crates/api/.ciabatta/workflows/build.yaml
cache:
  enabled: true
  gitignore: true
  cargo:
    package: api          # omit for what \`cargo build\` would build here; workspace: true for all
    profile: release      # debug (default) → target/debug, release → target/release
    artifacts: [bin]      # bin | lib | cdylib | dylib | staticlib
  inputs: ["assets/**/*"] # still allowed: anything outside the crates

steps:
  - name: compile
    run: cargo build --release -p api`}</Pre>
        <P>
          <C>ciabatta cache init</C> writes this for you when the directory has
          a <C>Cargo.toml</C> Cargo can read.
        </P>

        <SubHeading>Building the whole workspace</SubHeading>
        <P>
          Without <C>package</C>, the selection is what a bare{" "}
          <C>cargo build</C> builds from the manifest&apos;s directory: in a
          virtual workspace, its <C>default-members</C>, or every member when
          there are none; in a root <C>Cargo.toml</C> that is also a package,
          only that package. A step that runs <C>cargo build --workspace</C>{" "}
          builds more than that, and the members outside the set would be
          neither keyed on nor stored — editing one would hand back the old
          binaries. Say <C>workspace: true</C> instead:
        </P>
        <Pre>{`cache:
  enabled: true
  cargo:
    workspace: true      # every member, as --workspace
    exclude: [xtask]     # optional, as --exclude
    profile: release
    artifacts: [bin]

steps:
  - name: compile
    run: cargo build --workspace --exclude xtask --release`}</Pre>
        <P>
          <C>workspace: true</C> can&apos;t be combined with <C>package</C> or{" "}
          <C>packages</C>, and <C>exclude</C> only applies with it — each
          mismatch is an error, as is excluding a member that doesn&apos;t
          exist. An excluded member that a selected one depends on is still an
          input, since it&apos;s compiled into that member; it just isn&apos;t
          an output.
        </P>

        <SubHeading>Choosing the profile per run</SubHeading>
        <P>
          <C>profile</C> is <C>debug</C> (the default, what <C>cargo build</C>{" "}
          builds) or <C>release</C> — named by the <C>target/</C> directory the
          artifacts land in, so Cargo&apos;s <C>dev</C> is written <C>debug</C>.
          To pick it at run time, name an environment variable instead:
        </P>
        <Pre>{`cache:
  enabled: true
  cargo:
    package: api
    profile: \${CARGO_PROFILE:-release}   # or $CARGO_PROFILE, \${CARGO_PROFILE}
    artifacts: [bin]

steps:
  - name: compile
    run: cargo build -p api $([ "\${CARGO_PROFILE:-release}" = release ] && echo --release)`}</Pre>
        <P>
          The value is read from what the step runs with — its <C>.env</C>, the
          elected env profile, or the shell (
          <C>CARGO_PROFILE=debug ciabatta build</C>). Unset or empty, it is the
          default after <C>:-</C>, and without one <C>debug</C>. Any other value
          is an error that names the variable. The variable keys the cache like
          a declared <C>env</C> name, so a release build is never handed a debug
          build&apos;s binary.
        </P>

        <SubHeading>What it resolves to</SubHeading>
        <P>
          On every plan, ciabatta runs <C>cargo metadata --no-deps --offline</C>{" "}
          — nothing is downloaded, so it works on a machine that is offline or
          mid-build — and works out:
        </P>
        <FieldTable
          rows={[
            [
              "inputs",
              'Every package directory in the path-dependency closure of what was selected — the whole directory, because a build script or include_str! can read anything in it — plus every crate a [patch] or [replace] entry points at by path, any target source living outside its package ([[bin]] path = "../shared/main.rs"), the workspace Cargo.toml, Cargo.lock, and any rust-toolchain or .cargo/config between the manifest and the project root. Registry and git crates are pinned by Cargo.lock.',
            ],
            [
              "exclude",
              "The target directory Cargo reports (so CARGO_TARGET_DIR and build.target-dir are honoured), and any package nested inside the closure that isn't part of it — a fuzz/ crate, say. Git-ignored files are always left out of Cargo's half.",
            ],
            [
              "outputs",
              "The selected packages' artifacts of the kinds in artifacts, named per platform: app / app.exe, libcore.rlib, libext.so / .dylib / ext.dll, libc.a / c.lib — under target/<triple>/<profile>/ when the build is for a target triple (see below).",
            ],
            [
              "key",
              "The input files' hashes, the step's commands and the profile, plus what changes the code Cargo generates without touching a file: rustc -vV (the compiler release, commit and host — so another toolchain or another OS never reuses an artifact), and RUSTFLAGS, CARGO_ENCODED_RUSTFLAGS, CARGO_BUILD_RUSTFLAGS and CARGO_BUILD_TARGET, declared or not.",
            ],
          ]}
        />
        <P>
          The answer is remembered between runs and re-read the moment a
          manifest changes, so a new path dependency is picked up without anyone
          editing the workflow. Anything Cargo can&apos;t answer — no{" "}
          <C>cargo</C> on the machine, an unknown package, a crate outside the
          project — is an error that names the problem, never an empty key that
          hits forever. <C>ciabatta why api:compile</C> prints the packages it
          resolved to under <strong>cargo</strong>, and the paths themselves
          under <strong>files</strong>.
        </P>

        <SubHeading>Workspaces inside workspaces</SubHeading>
        <P>
          Ciabatta sub-workspaces (directories with their own <C>.ciabatta/</C>)
          and Cargo workspaces don&apos;t have to line up, and each combination
          does the right thing:
        </P>
        <Bullets
          items={[
            <>
              <strong>
                One Cargo workspace, one ciabatta sub-workspace per crate.
              </strong>{" "}
              Each writes its own <C>package:</C>. Cargo is asked once per Cargo
              workspace, and every crate&apos;s steps share the answer.
            </>,
            <>
              <strong>
                Several independent Cargo workspaces in one repository.
              </strong>{" "}
              Without <C>manifest:</C>, a step reads its own
              sub-workspace&apos;s <C>Cargo.toml</C>, then the root&apos;s — so
              each gets its own <C>Cargo.lock</C>, toolchain file and target
              directory, not the root&apos;s.
            </>,
            <>
              <strong>
                A crate that path-depends on a crate in another sub-workspace.
              </strong>{" "}
              Another sub-workspace&apos;s files are normally kept out of your
              inputs — it owns its own cache entry. A path dependency is the
              exception: its sources are compiled into your binary, so
              Cargo&apos;s half reaches in and keys on them, and <C>why</C>{" "}
              marks the package &quot;owned by sub-workspace …&quot;.
              Hand-written <C>inputs</C> still stop at the boundary.
            </>,
            <>
              <strong>A root step for the whole workspace.</strong>{" "}
              <C>cargo: {"{}"}</C> on a virtual manifest selects its default
              members — what <C>cargo build</C> there would build.
            </>,
          ]}
        />
        <Alert severity="warning" sx={{ my: 2, maxWidth: "78ch" }}>
          Every cached path is relative to the project root, so a path
          dependency or a target directory outside the project is refused rather
          than stored as a <C>../</C> path, which would escape its cache entry.
        </Alert>

        <SubHeading>Building for another target</SubHeading>
        <P>
          A build for a target triple writes to{" "}
          <C>target/&lt;triple&gt;/&lt;profile&gt;/</C> rather than{" "}
          <C>target/&lt;profile&gt;/</C>. The triple is worked out the way Cargo
          works it out: <C>target:</C> in the section, else{" "}
          <C>CARGO_BUILD_TARGET</C>, else <C>build.target</C> in the nearest{" "}
          <C>.cargo/config.toml</C> — a list there means one set of artifacts
          per triple, and a custom <C>.json</C> target spec is named by its file
          stem. Getting this wrong is not a miss but a wrong hit: the outputs
          looked for would be whatever host binary was left lying in{" "}
          <C>target/release/</C>.
        </P>
        <Pre>{`cache:
  enabled: true
  cargo:
    package: api
    profile: release
    target: x86_64-unknown-linux-musl   # or leave it to build.target / CARGO_BUILD_TARGET
    artifacts: [bin]

steps:
  - name: compile
    run: cargo build --release -p api --target x86_64-unknown-linux-musl`}</Pre>

        <SubHeading>
          What Cargo can&apos;t tell it — and how you&apos;ll find out
        </SubHeading>
        <P>
          Two things a build depends on are only known once it has run, and both
          are reported the moment they&apos;re seen — in the run log as the step
          finishes, in <C>ciabatta dry-run</C>, and in <C>ciabatta why</C> —
          with the line to add:
        </P>
        <FieldTable
          rows={[
            [
              "a file outside the crates",
              'include_str!("../../schemas/api.json"), or a build.rs reading ../proto. rustc\'s dep-info names it; the warning says to add it to cache.inputs — inputs: ["schemas/**"] — or a needs on the step that generates it.',
            ],
            [
              "a variable a build script reads",
              "A build.rs that prints cargo:rerun-if-env-changed=PAGE_SIZE. The output it leaves under target/…/build/ names it; the warning says to list it in the workflow's env:, which keys the cache on it.",
            ],
          ]}
        />
        <P>
          Nothing reports a variable Cargo or a C compiler reads on its own —{" "}
          <C>CC</C>, <C>CFLAGS</C> for a <C>cc</C>-crate build,{" "}
          <C>CARGO_PROFILE_RELEASE_LTO</C> — since nothing records it. If your
          build sets one, list it in <C>env:</C> too.
        </P>
        <Pre>{`# packages/storage/.ciabatta/workflows/build.yaml
env: [STORAGE_PAGE_SIZE]        # read by build.rs — the warning named it
cache:
  enabled: true
  gitignore: true
  inputs: ["schemas/**"]       # include_str!'d from outside the crate
  cargo:
    package: storage-engine
    profile: \${CARGO_PROFILE:-release}
    artifacts: [bin]`}</Pre>

        <SubHeading>Sharing through the remote cache</SubHeading>
        <P>
          Because <C>rustc -vV</C> is in the key, two machines share entries
          only when they build with the same compiler for the same host. Pin the
          toolchain with a <C>rust-toolchain.toml</C> — it&apos;s an input too,
          so bumping it rebuilds once everywhere — and CI and laptops on the
          same OS will hit each other&apos;s builds. A macOS laptop never gets a
          Linux CI binary, and an <C>.rlib</C> is never handed to a rustc that
          can&apos;t load it. If CI sets <C>RUSTFLAGS</C> and laptops
          don&apos;t, they&apos;re different builds, and the cache treats them
          so.
        </P>

        <SubHeading>Why didn&apos;t it hit?</SubHeading>
        <Bullets
          items={[
            <>
              <C>ciabatta why &lt;step&gt;</C> lists every file in the key, the
              variables, and the packages the closure reached — compare two
              machines&apos; output. Add <C>--all</C> for every file with its
              size.
            </>,
            <>
              Different <C>rustc -vV</C>: another toolchain, or the same version
              on another OS. The miss is correct; pin the toolchain to share.
            </>,
            <>
              <C>RUSTFLAGS</C> or <C>CARGO_BUILD_TARGET</C> set in one
              environment and not the other.
            </>,
            <>
              A new <C>[patch]</C> entry, or a path dependency added to any
              crate in the closure — both change the inputs.
            </>,
            <>
              Write <C>dir/**</C>, <C>dir/**/*</C> or just <C>dir</C> for
              everything under a directory: all three walk it.
            </>,
          ]}
        />

        <SubHeading>Asking rustc what it actually read</SubHeading>
        <P>
          After a build, rustc leaves a dep-info file next to each artifact (
          <C>target/release/api.d</C>) listing every source file it read —
          including an <C>include_str!(&quot;../../schemas/api.json&quot;)</C>{" "}
          that no glob would have guessed. Ciabatta compares that list with the
          step&apos;s inputs and warns about anything missing: in the run log as
          the step finishes, in <C>ciabatta dry-run</C>, in <C>ciabatta why</C>,
          and on the step on the <Link to="/run">Run page</Link>. Not reported:
          generated files under the target directory, crates from the registry,
          and anything a step in <C>needs</C> produced — a web bundle a{" "}
          <C>build.rs</C> embeds is that step&apos;s output, already keyed
          through its fingerprint. A warning means: add that path to{" "}
          <C>cache.inputs</C>, or a <C>needs</C> on the step that makes it.
        </P>

        <SubHeading>gitignore works without Cargo too</SubHeading>
        <P>
          <C>gitignore: true</C> on its own leaves out of <C>inputs</C> whatever
          git would ignore — every <C>.gitignore</C> in the tree and{" "}
          <C>.git/info/exclude</C>, but not your global excludes file, which
          differs between machines and would make keys unshareable. It applies
          to inputs only: outputs live in ignored directories almost by
          definition. Off unless set, because turning it on changes every
          existing key.
        </P>

        <SubHeading>Comments that don&apos;t rebuild</SubHeading>
        <Pre>{`# .ciabatta/ciabatta.yaml, at the repo's root
sha_without_comments: true`}</Pre>
        <P>
          With <C>sha_without_comments: true</C> at the top of the root config
          (beside <C>cache:</C>, not inside it), editing a comment or a blank
          line doesn&apos;t change a cache key. It covers Rust, Python,
          JavaScript and TypeScript, JSX included. Every other file, any source
          file that doesn&apos;t parse, and any over 1 MB is hashed as it is. Turning it on
          changes the key of every file with comments, so expect one rebuild.
        </P>
        <P>
          Strings are never touched, and a comment that something reads still
          counts: Rust doc comments (<C>{"///"}</C>, <C>{"//!"}</C>), Python
          docstrings, <C># type:</C> and <C># noqa</C>, and JavaScript comments
          holding an <C>@</C>, <C>eslint</C>, <C>webpack</C> and the like.
        </P>
        <P>
          A reused build is the one from before the comment moved, so line
          numbers in its panics and stack traces are the old ones, and so are
          any comments it copied into its output. A step that is about comments
          or layout, such as <C>cargo fmt --check</C> or a documentation build,
          should opt out with <C>sha_without_comments: false</C> in its
          workflow&apos;s or its own <C>cache:</C>. Otherwise it is skipped when
          it had something to say.
        </P>

        <SubHeading>What a run rebuilt</SubHeading>
        <P>
          When a run in the terminal or the TUI ends, it lists in green each
          step that ran because the cache couldn&apos;t answer for it, and why.
          On the run page, <strong>View → Actually ran</strong> draws the same
          thing as a graph.
        </P>

        <SubHeading>What the inputs leave out</SubHeading>
        <P>
          Four rules keep a path that <C>inputs</C> matches out of the key:{" "}
          <C>exclude</C>, an output pattern (an output is never an input),
          another sub-workspace (it caches its own files), and{" "}
          <C>gitignore: true</C>. Since 0.10.2 ciabatta says which rule took
          what. <C>dry-run</C> and <C>ciabatta why</C> print a{" "}
          <strong>left out</strong> line, such as{" "}
          <C>
            1 by .gitignore (generated/); 1 by `cache.exclude: src/vendor`
            (src/vendor/)
          </C>
          . On the <Link to="/run">Run page</Link>, a step&apos;s cache panel
          lists them, and its files &amp; hashes view has a{" "}
          <strong>Left out</strong> tab. A directory is named once, not file by
          file. When a file you expected is missing from a key, that tab shows
          which rule took it.
        </P>
        <P>
          A step whose inputs resolve to <em>no</em> file is not cached. That
          happens when a glob matches nothing, or when every file it matches is
          left out. A key over no files is a key over the command alone, so the
          first build would be served back forever, whatever the sources said.
          Before 0.10.2 that is what happened. Now the step runs every time, and
          its reason says why, with the rules that took its files.
        </P>

        <SubHeading>How long deciding takes</SubHeading>
        <P>
          Before a cached step runs, ciabatta works out its key: it resolves the{" "}
          <C>cache.cargo</C> closure, walks the checkout for what git ignores,
          and hashes the inputs. Since 0.7.3 that work is shared. One{" "}
          <C>cargo metadata</C> and one <C>rustc -vV</C> answer for every crate
          of a Cargo workspace, and a plan (<C>dry-run</C>, the run page&apos;s
          graph) walks and hashes each file once, not once per step. On an
          80-crate monorepo, a run where every step is reused went from about 32
          seconds to 5, and a <C>dry-run</C> from 21 to 2.
        </P>
        <P>
          While it decides, the step says so: on the{" "}
          <Link to="/run">Run page</Link> its node shows{" "}
          <strong>processing…</strong> with a moving bar, and its details a
          panel saying what is being worked out — instead of sitting at
          &ldquo;not started yet&rdquo; through what can be seconds on a
          workspace with a lot of inputs. The rest of the run keeps updating
          meanwhile: other steps&apos; logs and progress no longer wait for one
          step&apos;s hashing to finish.
        </P>
        <P>
          ciabatta&apos;s own state — <C>.ciabatta/history/</C>, and a{" "}
          <C>.ciabatta/cache/</C> left by a version before 0.9.1, in any
          sub-workspace — is never read as an input or walked, whether or not
          your <C>.gitignore</C> lists it. Before, a project that didn&apos;t
          list them had every step walk the store, which got slower with every
          build, and a step reading the whole tree (<C>inputs: [.]</C>) keyed on
          its own cache and never hit. Still add them to <C>.gitignore</C>, so
          they aren&apos;t committed.
        </P>
        <P>
          The store itself lives outside the checkout, in{" "}
          <C>~/.ciabatta/cache/projects/&lt;repo&gt;-&lt;hash&gt;/</C> — one
          directory per checkout — so <C>git clean -xdf</C> doesn&apos;t throw
          every cached build away. Set <C>CIABATTA_CACHE_DIR</C> to put it
          elsewhere, such as a CI runner&apos;s cache volume. An older in-tree
          store is moved there the first time it is used.
        </P>
      </>
    ),
  },
  {
    id: "env",
    group: "Start here",
    title: "Make a run depend on environment variables",
    body: (
      <>
        <P>
          Variables are the other half of what goes into a step, and there are
          three separate questions about them. Keeping them apart is most of
          what makes this straightforward:
        </P>
        <Bullets
          items={[
            <>
              <strong>Where does the value come from?</strong> — the <C>.env</C>{" "}
              chain, the ambient environment, CI, <C>-e</C>.
            </>,
            <>
              <strong>Must it be set?</strong> — <C>required_env</C>, checked
              before anything runs.
            </>,
            <>
              <strong>Does the result depend on it?</strong> — always, if
              it&apos;s declared. Every variable in a workflow&apos;s <C>env</C>{" "}
              and <C>required_env</C> is part of the cache key; <C>cache.env</C>{" "}
              is only for something a build reads from the ambient environment
              without declaring it.
            </>,
          ]}
        />

        <Pre>{`# packages/api/.ciabatta/workflows/build.yaml
env: [MODE]                           # used by every step, by name — the .env sets it
required_env: [API_URL, DEPLOY_TOKEN] # must be set, or the run won't start`}</Pre>
        <P>
          A workflow&apos;s <C>env</C> names variables, never values: which
          value <C>MODE</C> has is decided by the <C>.env</C> the run sources —
          and so by the elected env profile — or by the terminal. Unlike{" "}
          <C>required_env</C>, a name in <C>env</C> may be unset. On the run
          graph, required variables are drawn solid with a ✱ and optional ones
          dashed with a ?, each wired to the steps of the workflow that declares
          it. Past six variables the graph draws them as their groups —{" "}
          <em>required</em>, <em>optional</em> and <em>undeclared</em> —
          instead: click a group to list and search its variables, or use the
          search box above the graph, and the one you pick is drawn on its own.
        </P>
        <P>
          On a graph spanning several workflow files, a file with more than one
          step is drawn as a single stacked node — the <strong>Stack</strong>{" "}
          toggle above the graph turns this off. The strip across the top of the
          stack (<C>step 2 of 3 ▾</C>) opens the list of its steps; picking one
          puts it on top and opens its logs. The stack&apos;s border shows the
          worst status inside it, so a failed step underneath is never hidden.
        </P>
        <P>
          <strong>Fold phases</strong>, in the same menu, goes further: packages
          running the same workflow in the same phase become one node (
          <C>build</C>, <C>7 packages</C>), with a count of how they are going.
          Pick a package from the node&apos;s list to draw it on its own. It
          turns itself on once a graph has more than 20 nodes.
        </P>
        <P>
          <strong>Find a node</strong>, above the graph, rings every node whose
          name matches and dims the rest. Several words must all match, so{" "}
          <C>ui build</C> finds <C>ui:build:bundle</C>. Enter and Shift+Enter
          move between matches; Esc clears it.
        </P>
        <P>
          Two more switches in the <strong>View</strong> menu:{" "}
          <strong>Group by workspace</strong> sorts the graph into one row per
          sub-workspace (and turns Fold phases off, since a folded phase belongs
          to several), and <strong>Actually ran</strong> draws only the steps
          this run did the work of: nothing skipped, reused from the cache,
          carried over from an earlier run or not reached. Two steps joined
          through hidden ones are wired directly. The browser remembers how
          every switch in this menu was left, for the next run you open.
        </P>
        <P>
          Both lists key the cache. <C>required_env</C> values go in as a
          SHA-256 digest — that is where tokens get declared, and cache
          manifests are shared through the remote cache — so a new token still
          rebuilds, but the token itself is never written down. The run page
          shows <C>required_env</C>, then <C>env</C>, then the variables a
          step&apos;s <C>when</C>/<C>skip_if</C> conditions test, and marks each
          variable that is part of a cache key with a fingerprint.{" "}
          <C>REQUIRED_ENV</C>, the spelling before 0.6.0, still works. Commands
          and scripts aren&apos;t scanned for <C>$VAR</C> — guessing at shell
          text found loop counters and variables a script sets itself, and
          missed everything a build tool reads on its own — so a variable a step
          depends on belongs in one of the two lists.
        </P>

        <SubHeading>Where values come from</SubHeading>
        <P>
          Every variable is decided once per run, and every step sees that
          value. The search runs top to bottom, and{" "}
          <strong>the first source that sets the variable wins</strong>:
        </P>
        <Pre>{`1. the terminal                     shell, CI, git-derived CIABATTA_*, -e KEY=VALUE
2. workflow env files               env_file: on a workflow, e.g. .ciabatta/.env.{DEPLOY_ENV}
3. the workspace you ran from       .env (or the elected profile copied into it)  >  .env.default
4. each enclosing workspace         .env (or the elected profile copied into it)  >  .env.default
   …
5. the monorepo root                .env (or the elected profile copied into it)  >  .env.default`}</Pre>
        <Bullets
          items={[
            <>
              <strong>The terminal always wins.</strong> Exporting a variable,
              or passing <C>-e KEY=VALUE</C>, overrides every file, for that run
              only.
            </>,
            <>
              <strong>Workflow files come next.</strong> A workflow&apos;s own{" "}
              <C>env_file</C> is more specific than any workspace&apos;s{" "}
              <C>.env</C>. One whose <C>{"{PLACEHOLDER}"}</C> is unset is
              skipped.
            </>,
            <>
              <strong>Where you run from matters.</strong>{" "}
              <C>cd packages/api &amp;&amp; ciabatta build</C> searches{" "}
              <C>packages/api</C> first, then each workspace above it, then the
              root. A sibling package&apos;s files are never searched.
            </>,
            <>
              <strong>Runs in this app see the terminal too.</strong>{" "}
              <C>ciabatta build --gui</C> hands the daemon the terminal&apos;s
              environment and the directory you typed it in, so the run searches
              from there and an exported variable wins exactly as it would in
              the terminal. A run started later from the{" "}
              <Link to="/run">Run page</Link> uses the environment of the last
              terminal that ran that workspace with <C>--gui</C>; restart the
              daemon to forget it.
            </>,
            <>
              <strong>Within one workspace,</strong> the <C>.env</C> beats the
              defaults file: <C>env_default</C> if declared, otherwise a{" "}
              <C>.env.default</C> beside it. An elected profile <em>is</em> the{" "}
              <C>.env</C>: <C>ciabatta env use &lt;name&gt;</C> (or{" "}
              <C>--env-profile &lt;name&gt;</C>) copies each workspace&apos;s{" "}
              <C>.ciabatta/.env.&lt;name&gt;</C> into its <C>.env</C>, backing
              up a <C>.env</C> somebody wrote to <C>.env.bak</C> first. A{" "}
              <C>.env.example</C> is never a source of values.
            </>,
            <>
              <strong>Nothing found?</strong> The variable is unset, and a{" "}
              <C>required_env</C> variable that is unset stops the run before
              any step starts. The terminal says so in yellow, names each
              missing variable, and lists every way to set it with the names
              filled in — as a custom argument (
              <C>ciabatta deploy ... --api-token=…</C>), with{" "}
              <C>-e API_TOKEN=…</C>, in which <C>.env</C>, or exported in the
              shell — so the fix can be copied straight out of the message.
            </>,
          ]}
        />
        <P>
          The <strong>profile</strong> is chosen first:{" "}
          <C>--env-profile &lt;name&gt;</C> (or the launcher&apos;s profile
          picker), else <C>CIABATTA_ENV_PROFILE</C> from the terminal, else
          none. The report before each run groups the variables under a header
          per source file, naming where they came from and why that source won;
          every variable on the <Link to="/run">Run page</Link> carries the same
          reason, and which files it overrode:
        </P>
        <Pre>{`$ cd packages/api && ciabatta build --env-profile staging
Environment for 'build' — 4 variable(s) this run depends on
  profile: staging — --env-profile staging on the command line, so each workspace's .ciabatta/.env.staging is copied into its .env
  precedence: terminal > packages/api/.ciabatta/.env.staging > .env > .env.default (first to set it wins)
  packages/api/.ciabatta/.env.staging (profile staging) — the elected profile, copied into this workspace's .env and searched in its place
    API     staged
    SHARED  from-api-staging  [overrides .env · used by api:hello]
  .env — the first .env in the search (from where the run started, up to the root) to set these
    REGION  global            [overrides .env.default]
  .env.default (defaults) — nothing searched before it sets these
    TIER    dev`}</Pre>
        <Pre>{`# packages/api/.ciabatta/ciabatta.yaml
workspace:
  env_file: .env              # the default; set it to point somewhere else
  env_default: .env.example   # the checked-in template .env is generated from
  # env: { LOG_LEVEL: info }  # DEPRECATED (0.6.4): put LOG_LEVEL=info in the
  #                           # template instead, and list LOG_LEVEL in the
  #                           # workflows' \`env:\``}</Pre>
        <P>
          A missing <C>.env</C> is generated from that template at the start of
          a run, for the project and for every sub-workspace the run touches. It
          never overwrites a file that exists. Commit the template, never the{" "}
          <C>.env</C>.
        </P>

        <SubHeading>Refusing to start without one</SubHeading>
        <Pre>{`# packages/api/.ciabatta/workflows/build.yaml
required_env: [API_URL, DATABASE_URL]`}</Pre>
        <P>
          Checked before the first step runs, so a missing token fails in a
          second with the name of what&apos;s missing, rather than fifteen
          minutes in with a stack trace. Starting the run from this app asks you
          for the values instead of refusing — that is the same check, answered
          in a dialog.
        </P>

        <SubHeading>Variables the result depends on</SubHeading>
        <P>
          This is the one people miss. A build whose output differs by{" "}
          <C>PROFILE</C> has to <em>say</em> so, or switching profiles silently
          reuses the other one&apos;s artifacts:
        </P>
        <Pre>{`cache:
  env: [PROFILE, TARGET_ARCH]`}</Pre>
        <P>
          Ciabatta can tell you which ones you forgot. It records every variable
          a step actually reads — from its command, its working directory and
          its conditions — and the <Link to="/run">Run page</Link> flags any
          that are read but not declared, because those are precisely the ones a
          change to which will not invalidate anything.
        </P>

        <SubHeading>Using one in a step</SubHeading>
        <Pre>{`steps:
  - name: deploy
    run: ./deploy.sh --to "$RUN_ENV"
    # Only in production, and never from a developer's laptop:
    when: env.RUN_ENV == prod
    skip_if: env.IS_LOCAL
    # No env: here. A step can't set values (removed in 0.6.4): put
    # DEPLOY_TIMEOUT=600 in the .env and list DEPLOY_TIMEOUT in the
    # workflow's env: list.`}</Pre>

        <SubHeading>Env profiles</SubHeading>
        <P>
          A profile is a whole <C>.env</C> for one situation, kept in a
          workspace&apos;s <C>.ciabatta/</C> folder as <C>.env.&lt;name&gt;</C>:{" "}
          <C>.ciabatta/.env.dev</C>, <C>packages/api/.ciabatta/.env.staging</C>.
          Electing one copies it into the <C>.env</C> of every workspace that
          has it, <em>replacing</em> what was there. A <C>.env</C> somebody
          wrote is backed up first to <C>.env.bak</C> (or the next free{" "}
          <C>.env.bak.N</C>, never overwriting an earlier backup); an unedited
          copy of a profile isn&apos;t, since the profile file can make it
          again. The copy&apos;s first line says which profile it came from.
          Templates (<C>.env.example</C> and friends) and backups are never
          profiles.
        </P>
        <Pre>{`ciabatta env show build                 # what \`ciabatta build\` would see, nothing run
ciabatta env list                       # the profiles here, and what each .env is now
ciabatta env use dev                    # copy each .ciabatta/.env.dev into its .env
ciabatta env use dev --dry-run          # say what would be copied, change nothing
ciabatta build --env-profile dev        # the same copy, then the run (also --env_profile)`}</Pre>
        <P>
          Add <C>.env.bak*</C> to <C>.gitignore</C>: a backup holds what the{" "}
          <C>.env</C> held, and ciabatta warns when git would pick one up. A{" "}
          <C>--dry-run</C> copies nothing but reports the values the run would
          see, because an elected profile&apos;s file stands in for the{" "}
          <C>.env</C> in the search.
        </P>
        <P>
          The profile in force travels with the run as{" "}
          <C>CIABATTA_ENV_PROFILE</C>, so a step can read which one it&apos;s
          under. The launcher on the <Link to="/run">Run page</Link> has a
          picker with the same list.
        </P>

        <SubHeading>Custom arguments</SubHeading>
        <P>
          Everything after a bare <C>...</C> on a workflow run belongs to the
          workflow, not to ciabatta — so a custom <C>--force</C> there is yours,
          never mistaken for the real one. Each becomes an environment variable
          of its own name, upper-cased, with <C>-</C> and <C>.</C> turned into{" "}
          <C>_</C>:
        </P>
        <Pre>{`ciabatta build ... --target=arm64 --region eu --verbose dry-deploy=1
#   TARGET=arm64   REGION=eu
#   VERBOSE=true   DRY_DEPLOY=1`}</Pre>
        <P>
          An argument is a variable set from the terminal like any other: it
          satisfies <C>required_env</C>, so a workflow that requires{" "}
          <C>TARGET</C> runs with <C>... --target=arm64</C> alone. And it comes
          first: an argument beats the same name set in your shell, by <C>-e</C>
          , or in any <C>.env</C> file. The report before the run says so — its
          precedence line starts <C>arguments after ... &gt; terminal</C>, and
          an argument that replaced a terminal value is marked{" "}
          <C>overrides the terminal</C>.
        </P>
        <P>
          They are listed apart from the rest of the environment, in yellow — in
          the summary printed before a run, in the terminal UI&apos;s log, and
          on the run&apos;s page — because they exist only in the command that
          was typed, and the next run won&apos;t have them unless they&apos;re
          typed again. If a run needs them every time, that&apos;s what a
          profile is for: put them in <C>.env.&lt;name&gt;</C> and run with{" "}
          <C>--env-profile &lt;name&gt;</C>. The launcher takes them too, and{" "}
          <strong>Run again</strong> repeats them.
        </P>

        <SubHeading>When somebody changes the variables</SubHeading>
        <P>
          Ciabatta snapshots the names its <C>.env</C> files define, and value{" "}
          <em>hashes</em> — never the values. When they move, because someone
          pulled a branch that adds a required variable, the next run says which
          ones changed before it starts. The same drift shows as a banner above
          the launcher on the <Link to="/run">Run page</Link>.
        </P>
        <Pre>{`ciabatta build -e API_URL=http://localhost:8080   # one run, one value
eval "$(ciabatta source)"                        # load the CIABATTA_* vars into your shell`}</Pre>
      </>
    ),
  },

  {
    id: "features",
    group: "Start here",
    title: "Build features are inputs too",
    body: (
      <>
        <P>
          A feature is a build-shaping switch: telemetry compiled in or not, the
          new UI or the old one, the fast test suite or the slow one. Any
          environment variable named <C>CIABATTA_FEAT_&lt;NAME&gt;</C> is one.
        </P>
        <Pre>{`CIABATTA_FEAT_NEW_UI=1 ciabatta build`}</Pre>
        <P>
          Nothing is declared anywhere. The name after the prefix is the feature
          — <C>new_ui</C> above — matched case-insensitively, with <C>-</C> and{" "}
          <C>_</C> treated alike. An empty value, or <C>0</C>, <C>false</C>,{" "}
          <C>no</C> or <C>off</C>, turns the feature off; anything else turns it
          on. The same variable set in any <C>.env</C> the run sources counts
          identically, because features are read after the whole <C>env_file</C>{" "}
          chain has been layered in.
        </P>
        <P>A run says what it saw before it starts a step:</P>
        <Pre>{`[build] features: new_ui (off: telemetry)`}</Pre>

        <SubHeading>Gating a step</SubHeading>
        <P>
          Steps condition on features the way they condition on anything else,
          with the feature spelled as a feature rather than as a variable:
        </P>
        <Pre>{`steps:
  - name: bundle-new-ui
    run: yarn build:next
    when: "feature.new_ui"

  - name: bundle-legacy
    run: yarn build
    skip_if: "feature.new_ui"`}</Pre>
        <P>
          <C>!feature.x</C> negates, and the bare <C>CIABATTA_FEAT_NEW_UI</C>{" "}
          still works if you would rather write the variable out. Every step
          also gets <C>CIABATTA_FEATURES</C> — the enabled features, sorted and
          comma-separated — for scripts that want to pass the whole set on to
          something else rather than test one name.
        </P>

        <SubHeading>They are part of the cache key</SubHeading>
        <P>
          An artifact built with a feature on is not reusable by a build with it
          off. Before this, saying so meant listing the variable under{" "}
          <C>cache.env</C>, where one forgotten line silently served the other
          configuration&apos;s artifacts. Anything named with the prefix is in
          the key by construction, so that mistake is no longer available.
        </P>
        <P>
          A feature explicitly turned <em>off</em> is deliberately not in the
          key: <C>CIABATTA_FEAT_X=0</C> produces the same artifacts as never
          mentioning <C>X</C>, and giving them different keys would cost a
          rebuild to prove they were the same. It is still reported, so a
          misspelled name that did nothing does not look like one that worked.
        </P>
      </>
    ),
  },
  {
    id: "workflow-file",
    group: "Start here",
    title: "What goes in a workflow file",
    body: (
      <>
        <P>
          One file, one workflow, named after the file. Here is a realistic one
          using most of what there is — a build with a slow step that can time
          out, retry, and fall through to a recovery branch if it still fails:
        </P>
        <Pre>{`# packages/api/.ciabatta/workflows/build.yaml
description: Build and package the api binary
owner: API Team
requires: [sh, cargo]            # checked before anything runs
tags: [backend]                  # every step here inherits these

required_env: [API_URL]

# Other packages' workflows that must finish first, on top of whatever
# workspace.depends_on already says.
needs: [proto:generate]

# Started before the first wave and stopped when the run ends. Nothing waits
# for these — they're the mock API the integration tests call. Their output
# is their node's log, like any other step's.
background: [mock-api:serve]

# Run once everything else is over, whichever way it went — they see
# CIABATTA_RUN_OUTCOME (succeeded or failed). Clean-up and reporting go here.
after: [db:teardown]

cache:
  enabled: true
  inputs:  ["packages/api/src/**/*", "packages/api/Cargo.toml", "Cargo.lock"]
  outputs: ["packages/api/target/release/api", "packages/api/dist/**/*"]
  exclude: ["packages/api/target"]
  env:     [PROFILE]

steps:
  - name: compile
    description: Compile the service binary
    run: cargo build --release
    tags: [slow]
    timeout: 10m
    retries: 1                   # one more go, for a flaky mirror
    on_error: fix-build          # and if it still fails, go here

  - name: package
    description: Tar the binary up for publishing
    run: tar czf dist/api.tgz -C target/release api
    needs: [compile]             # names a step in THIS file

  - name: smoke
    description: Hit the packaged service once
    script: scripts/smoke.sh     # a bash script, path relative to the step's cwd
    needs: [package]
    continue_on_error: true      # report it, don't take the run down
    # warn_on_error: true        # ...or: only a warning — dependents still run
    when: env.RUN_SMOKE          # only when that's truthy

  # A recovery node: not part of the success graph, entered only when compile
  # fails. In a terminal you're offered the choice; in this app it's a button.
  - name: fix-build
    recover: true
    retry: compile               # re-run this once a fix succeeds
    message: "api failed to build. What should I try?"
    options:
      - label: Clean the output directory and rebuild
        run: rm -rf target dist
        default: true            # what CI picks, where nobody is watching
      - label: Regenerate the stubs, in case they're stale
        run: cd ../proto && sh scripts/generate.sh`}</Pre>

        <SubHeading>The fields, in one place</SubHeading>
        <P>Top of the file — these apply to every step in it:</P>
        <FieldTable
          rows={[
            [
              "description",
              "What running this accomplishes. ciabatta list prints it.",
            ],
            ["owner", "Who to ask. Falls back to the sub-workspace's owner."],
            [
              "tags",
              "Labels for search and --filter tag:<name>. Steps inherit them.",
            ],
            [
              "requires",
              "Executables that must be on PATH, checked before the run starts.",
            ],
            ["needs", "Workflows in OTHER packages that must finish first."],
            [
              "background",
              "Workflows that must be RUNNING for this one to finish — a mock API, a database. Started first, gate nothing, stopped at the end. What they print is their node's log, like any other step's.",
            ],
            [
              "after",
              "Workflows to run once this run is over, whichever way it went — clean-up, reports, notifications. Never blocked by a failure upstream; they see CIABATTA_RUN_OUTCOME (succeeded or failed), so a step can say when: env.CIABATTA_RUN_OUTCOME == failed. Their own failure fails a run that had passed; a stopped run skips them. Drawn last, marked ↪ after.",
            ],
            [
              "required_env",
              "Variables that must be set and non-empty, or the run is refused up front.",
            ],
            [
              "env_file",
              ".env path(s) relative to the package, sourced before the graph runs.",
            ],
            ["env", "Variables applied to every step here."],
            ["cache", "What this workflow's builds read, write and key on."],
            [
              "wave_grouping",
              "A label. Workflows that share one are drawn starting in the same wave, where needs allows. Display only — it never changes what runs when.",
            ],
            [
              "steps",
              "The steps. Order in the file doesn't matter — needs does.",
            ],
          ]}
        />
        <P>And inside a step:</P>
        <FieldTable
          rows={[
            ["name", "Unique; the target of needs, on_error and retry."],
            [
              "run / script",
              "An inline shell command, or a bash script path. Exactly one.",
            ],
            [
              "description",
              "One line. ciabatta list -v prints it, so nobody has to open the file.",
            ],
            [
              "needs",
              "Steps in THIS file that must succeed first. Cross-package dependencies go on the workflow's needs.",
            ],
            [
              "cwd",
              "Where the action runs, relative to the project root. Defaults to the package's own directory.",
            ],
            [
              "when / skip_if",
              "Conditions: VAR == value, VAR != value, VAR, !VAR. when must all hold; skip_if skips when any does.",
            ],
            [
              "timeout",
              'Wall-clock limit — "90s", "10m", "1h30m". Past it the step is killed and the rest of the graph carries on.',
            ],
            [
              "retries",
              "Extra attempts on failure, for transient errors. Default 0.",
            ],
            [
              "continue_on_error",
              "Don't fail the run: skip this step's dependents, carry on elsewhere, report at the end.",
            ],
            [
              "warn_on_error",
              "Treat a failure as a warning: the step counts as done, its dependents run, and the run still succeeds.",
            ],
            [
              "greedy",
              "Run this step alone: it waits for whatever is already running to finish, and nothing else starts until it's done. See A step that runs alone.",
            ],
            [
              "tty",
              "Give the command a terminal to print to, not a pipe. See A step that needs a terminal.",
            ],
            ["on_error", "Jump to this recovery node instead of aborting."],
            ["tags / owner", "Labels and ownership for this step alone."],
            [
              "kind",
              "The phase this belongs to. Cosmetic, except push and pull, which select the registry action.",
            ],
            [
              "registry / publish_path / artifact",
              "For push and pull: the registry, what moves where. A pull can list several with artifacts — see Pulling from Nexus.",
            ],
            [
              "cache",
              "Cache settings for this step alone, layered over the workflow's field by field.",
            ],
          ]}
        />
        <Alert severity="info" sx={{ my: 2, maxWidth: "78ch" }}>
          <strong>A process that never exits?</strong> Put it in a workflow of
          its own and name it in the <C>background:</C> array. It starts before
          the first step, nothing waits for it, and it stops when the run ends;
          its output shows in its own node. To keep a dev server after that,
          start it with <C>ciabatta watch &lt;command&gt;</C>. The{" "}
          <C>persistent:</C> key was removed in 0.9.0, and a config still
          setting it to <C>true</C> is refused with these directions.
        </Alert>

        <SubHeading>A step that runs alone</SubHeading>
        <P>
          Steps whose <C>needs</C> are met run side by side. A step that wants
          the whole machine to itself — a link that eats every gigabyte of
          memory, a benchmark, two things that fight over one port or lock
          file — says <C>greedy: true</C>:
        </P>
        <Pre>{`  - name: link
    run: cargo build --release
    needs: [codegen]
    greedy: true                 # nothing else runs while this does`}</Pre>
        <P>
          A greedy step still waits for its <C>needs</C>. Once they are met it
          also waits for every step already running to finish, and while it
          waits nothing new starts, so it isn&apos;t held up behind a stream of
          other ready steps. While it runs, nothing else starts. When it ends,
          the graph goes back to running in parallel. Background tasks keep
          running throughout: the graph never waits for them. The Workspace
          page and <C>ciabatta list</C> mark the step <em>greedy</em>.
        </P>

        <SubHeading>A step that needs a terminal</SubHeading>
        <P>
          A step&apos;s output goes into a pipe, and some tools print less when
          they see one: <C>expo start</C> leaves out its QR code. With{" "}
          <C>tty: true</C> the command gets a terminal to print to, 100 columns
          wide, and the code shows up in the terminal view and the web app:
        </P>
        <Pre>{`  - name: expo
    run: npx expo start
    tty: true`}</Pre>
        <P>
          It still can&apos;t read keys, so shortcuts a tool lists don&apos;t
          work; use <C>ciabatta input</C> to ask a question. Leave it off
          otherwise: many tools swap plain lines for progress bars in a
          terminal. Expo also hides the code when <C>CI</C> is set. On Windows
          it has no effect, and the step&apos;s log says so.
        </P>

        <SubHeading>Publishing is a step too</SubHeading>
        <P>
          A step with <C>kind: push</C> moves an artifact to one of the
          registries declared in the root config. It sits on the graph and
          declares what it needs, so it cannot run before the artifact exists:
        </P>
        <Pre>{`  - name: publish
    kind: push
    registry: nexus
    artifact: dist/api.tgz
    publish_path: "team/api/{CIABATTA_COMMIT}/api.tgz"
    needs: [package]`}</Pre>
        <P>
          <C>kind: pull</C> is the same thing the other way. Every Nexus format
          can do both. A <C>raw</C> repository uses plain HTTP, and{" "}
          <C>publish_path</C> can be a file or a whole folder. For <C>npm</C>{" "}
          and <C>pypi</C> a push reads the package from what it publishes, so a
          pull names it in <C>publish_path</C>; <C>artifact</C> is where it
          lands, and it is downloaded rather than installed, without its
          dependencies:
        </P>
        <Pre>{`  - name: fetch-sdk
    kind: pull
    registry: sdk                       # format: npm  (runs npm pack)
    publish_path: "@acme/sdk@1.2.3"
    artifact: vendor                    # or vendor/sdk.tgz

  - name: fetch-tool
    kind: pull
    registry: tools                     # format: pypi  (runs pip download)
    publish_path: "my-tool@{TOOL_VERSION}"
    artifact: vendor`}</Pre>
        <P>
          Pulls have a page of their own — the formats, pulling by branch, and
          working off the network: see <a href="#pulling">Pulling from Nexus</a>
          .
        </P>

        <SubHeading>Taking on a cloud identity: assume_role</SubHeading>
        <P>
          A push into another account needs that account&apos;s credentials, and
          so does the deploy after it. <C>kind: assume_role</C> is a step of its
          own that takes on an IAM role. The steps that name it in <C>needs</C>{" "}
          run with the short-lived credentials it got back (
          <C>AWS_ACCESS_KEY_ID</C>, <C>AWS_SECRET_ACCESS_KEY</C>,{" "}
          <C>AWS_SESSION_TOKEN</C>), so a build, a push and a terraform step can
          each run as the account they touch:
        </P>
        <Pre>{`  - name: aws-images
    kind: assume_role
    role: arn:aws:iam::\${IMAGES_ACCOUNT}:role/Publisher   # \${VAR}s come from the run's env
  - name: aws-dev
    kind: assume_role
    role: arn:aws:iam::\${DEV_ACCOUNT}:role/Deploy
    session_duration: 1h                                   # 15m-12h, default 1h

  - name: publish
    kind: push
    needs: [build, aws-images]
    registry: s3_images
  - name: terraform
    needs: [publish, aws-dev]
    run: terraform apply -auto-approve`}</Pre>
        <Bullets
          items={[
            <>
              <strong>Only direct dependents get the credentials.</strong> The
              rest of the graph keeps the run&apos;s own, and a step may need at
              most one <C>assume_role</C> step.
            </>,
            <>
              <strong>Nothing keeps them.</strong> They are never logged, cached
              or part of a cache key. The step itself is never cached: it runs
              each time, and it doesn&apos;t make what follows rebuild.
            </>,
            <>
              <strong>Already there means no change.</strong> When the current
              credentials are already in the role&apos;s account, as in a CI job
              that assumed a role before calling ciabatta, the step passes them
              through. The same workflow then runs whole from one identity that
              hops between accounts, or one <C>--filter</C> slice at a time
              under a role per slice.
            </>,
            <>
              It calls the <C>aws</C> CLI, so that has to be on the machine
              running the step. AWS holds a role assumed from an assumed role to
              one hour, whatever <C>session_duration</C> asks for.
            </>,
          ]}
        />

        <SubHeading>Lining waves up: wave_grouping</SubHeading>
        <P>
          Waves come from <C>needs</C>: each step sits one wave after the latest
          thing it waits for. That is right for running, but it can scatter
          workflows you think of together — three packages&apos; <C>lint</C>{" "}
          workflows in waves 1, 1 and 3 because one of them waits on a build.
          Give them the same <C>wave_grouping</C> and they are drawn together:
        </P>
        <Pre>{`# packages/*/.ciabatta/workflows/lint.yaml
wave_grouping: lint
steps:
  - name: check
    run: ./lint.sh`}</Pre>
        <P>
          As a last step after the waves are worked out, each workflow in a
          group moves later — never earlier — to start where the latest of them
          starts, and whatever waits on a moved workflow moves with it. A
          workflow that needs another member of its own group can&apos;t share
          its wave, so it simply follows it. The rules of waves always win: no
          step is ever drawn before a step it needs. It changes the drawing only
          — the run graph, the workspace page, <C>--graph</C> and the TUI —
          while the engine still starts every step the moment its <C>needs</C>{" "}
          are met.
        </P>

        <SubHeading>Checking it as you type</SubHeading>
        <P>
          The schemas that back all of this are served by this daemon and
          understood by VS Code and Zed — see <a href="#editors">Editors</a> for
          the two-minute setup. <C>ciabatta config reference</C> prints the same
          thing in a terminal.
        </P>
      </>
    ),
  },
  {
    id: "bazel",
    group: "Start here",
    title: "Let Bazel draw the graph",
    body: (
      <>
        <P>
          A repository that already builds with Bazel has written its
          dependency graph down once, precisely, in its <C>BUILD</C> files.
          Writing it again as <C>depends_on</C> entries is asking for the two to
          drift. Set <C>build_backend</C> in the root{" "}
          <C>.ciabatta/ciabatta.yaml</C> and ciabatta asks Bazel instead:
        </P>
        <Pre>{`# .ciabatta/ciabatta.yaml at the monorepo root
build_backend: bazel     # ciabatta (the default) | bazel | mixed
workspace:
  umbrella: true`}</Pre>
        <Bullets
          items={[
            <>
              <C>ciabatta</C> — the default, and what every project did before
              0.12.0: the edges between sub-workspaces are their{" "}
              <C>depends_on</C> and <C>needs</C>.
            </>,
            <>
              <C>bazel</C> — the edges come from Bazel&apos;s build graph, and
              only from there. A <C>depends_on</C> or <C>needs</C> entry is read
              as a Bazel target (<C>proto:gen</C> as <C>//proto:gen</C>) and
              ignored when there&apos;s no such target; <C>self:</C> needs still
              order workflows within one sub-workspace, which Bazel has no way
              to say.
            </>,
            <>
              <C>mixed</C> — both, resolved together: Bazel&apos;s edges, and
              the declared ones on top, where a name can be a ciabatta workflow
              or a Bazel target. For a repository only partly on Bazel, or with
              ordering Bazel can&apos;t see (a deploy that has to follow a
              migration).
            </>,
          ]}
        />
        <SubHeading>How the edges are read</SubHeading>
        <P>
          ciabatta runs{" "}
          <C>bazel query &apos;//...:*&apos; --output=streamed_jsonproto</C>{" "}
          in the Bazel workspace (the nearest <C>MODULE.bazel</C> or{" "}
          <C>WORKSPACE</C> at or above the monorepo root). Every target belongs
          to the sub-workspace whose directory holds its package — the deepest
          one, so a nested sub-workspace owns its own packages. Sub-workspace{" "}
          <em>A</em> depends on <em>B</em> when a target of <em>A</em>&apos;s
          depends on one of <em>B</em>&apos;s, directly or through packages no
          sub-workspace owns.
        </P>
        <P>
          An edge from Bazel means exactly what a bare <C>depends_on: [B]</C>{" "}
          means: <em>A</em>&apos;s <C>build</C> runs after <em>B</em>&apos;s{" "}
          <C>build</C>, when <em>B</em> has one. Nothing else changes — the
          steps, the graph on the run page, the cache and the run itself are all
          as they were; only where the arrows between sub-workspaces come from
          is different. <C>ciabatta list</C>, the Workspace page and the graph
          editor show the dependencies Bazel found.
        </P>
        <P>
          Bazel&apos;s answer is remembered until a <C>BUILD</C>,{" "}
          <C>BUILD.bazel</C>, <C>.bzl</C> or <C>MODULE.bazel</C> file changes. A
          package that doesn&apos;t load fails the graph rather than quietly
          leaving its edges out, and so does a missing <C>bazel</C>: set{" "}
          <C>CIABATTA_BAZEL</C> to use <C>bazelisk</C> or a binary off{" "}
          <C>PATH</C>. A cycle between sub-workspaces — targets in each
          depending on the other, often through a package that belongs to the
          root — is reported with the sub-workspaces involved.
        </P>
        <P>
          Whatever Bazel accepts is read the same way: legacy and symbolic
          macros (finalizers too), <C>select()</C> — every branch counts, since
          which one applies depends on flags a query can&apos;t know — aliases,
          transitions, toolchains, <C>test_suite</C>s, <C>.bazelignore</C>,
          external <C>bazel_dep</C> modules, and target names with spaces,
          quotes or <C>+=,~</C> in them.
        </P>
        <SubHeading>Depending on a Bazel target</SubHeading>
        <P>
          Under <C>bazel</C> or <C>mixed</C>, a <C>needs</C> or{" "}
          <C>depends_on</C> entry may be a Bazel label. It becomes a node of
          its own — <C>bazel build</C> of that target, run from the
          sub-workspace that owns its package — ahead of whatever waits for
          it. On a workflow&apos;s <C>needs</C> the whole workflow waits; on a
          step&apos;s, only that step does:
        </P>
        <Pre>{`# web/.ciabatta/ciabatta.yaml
workflows:
  build:
    needs: ["//proto:gen"]        # the workflow waits for this target
    steps:
      - name: site
        run: npm run build
        needs: ["@local_mod", "//third_party/vendored"]   # this step does
      - name: server
        bazel: //web:server       # a step that is a Bazel build
        needs: [site]`}</Pre>
        <P>
          Labels are checked against Bazel&apos;s graph, so a typo fails the
          compile rather than the run; labels in another repository
          (<C>@repo//…</C>) can&apos;t be checked from here, and are left to
          Bazel. The Bazel targets a run names are ordered among themselves by
          Bazel&apos;s own graph. Their nodes leave ciabatta&apos;s cache off —
          Bazel has its own — and say they write nothing ciabatta tracks, so
          the steps after them are still keyed on their own inputs.
        </P>
        <P>
          A step with <C>bazel:</C> builds that target (or pattern:{" "}
          <C>//api/...</C>, <C>//web:all</C>) as its action;{" "}
          <C>bazel: api:server</C> is read as <C>//api:server</C>. Alongside a{" "}
          <C>run:</C> it only marks the step as Bazel&apos;s. Every Bazel node
          carries the Bazel mark in the top right corner on the run page, the
          Workspace page and the build server&apos;s graph, so it&apos;s
          clear at a glance which nodes ciabatta runs and which it hands to
          Bazel.
        </P>
        <SubHeading>One name, two meanings: mixed mode</SubHeading>
        <P>
          In <C>mixed</C>, an entry that isn&apos;t a label is tried as a
          ciabatta workflow first (<C>proto</C>, <C>proto:gen</C>) and as a
          Bazel target second (<C>//proto:proto</C>, <C>//proto:gen</C>); when
          it&apos;s neither, the error says both what ciabatta and what Bazel
          made of it. A name that is <em>both</em> means the ciabatta one —
          and since that&apos;s easy to miss, <C>ciabatta self lint</C>{" "}
          reports every such overlap in <C>mixed</C> mode:
        </P>
        <Pre>{`✗ api/.ciabatta/ciabatta.yaml
  api:hot
    'api:hot' names both the 'hot' workflow of sub-workspace 'api' and the
    Bazel target //api:hot (build_backend is 'mixed'). A dependency on
    'api:hot' means the ciabatta one; write '//api:hot' for the Bazel target,
    or rename one of them so the name says which.`}</Pre>
        <P>
          A sub-workspace named after its package&apos;s same-named target
          (<C>web</C> and <C>//web:web</C>) is an overlap too. Write labels in
          full where you mean Bazel, or rename one side; under{" "}
          <C>bazel</C> there&apos;s nothing to report, since a ciabatta
          workflow can&apos;t be named there.
        </P>
      </>
    ),
  },
  {
    id: "pulling",
    group: "Start here",
    title: "Pulling from Nexus",
    body: (
      <>
        <P>
          A step with <C>kind: pull</C> fetches an artifact from a registry into
          the working tree. It is a node on the graph like any other, so
          whatever <C>needs</C> it waits until the artifact is there. Nexus is
          the registry it does the most for: every Nexus format pulls, a pull by
          commit finds the newest build on your branch, and everything pulled is
          kept on this machine so the build still works off the network.
        </P>

        <SubHeading>The step</SubHeading>
        <FieldTable
          rows={[
            [
              "kind: pull",
              "Selects the built-in pull. Give the step a run or script instead and that runs in its place — it is still a pull node on the graph, but ciabatta can't cache or prefetch what your command fetches.",
            ],
            [
              "registry",
              "A registries: entry from the root config: the Nexus host, its repository and its format.",
            ],
            [
              "publish_path",
              'What to fetch. For raw, a path in the repository — a file, or a folder pulled file by file. For npm and pypi, a package spec: "@acme/sdk@1.2.3", "my-tool@1.2.3" (no version takes the newest). {VAR} substitution works in all three.',
            ],
            [
              "artifact",
              "Where it lands, relative to the step's directory (default: the directory itself). For npm, a .tgz file name works too.",
            ],
            [
              "artifacts",
              "Several things to fetch from the one registry, in place of publish_path and artifact: a list of entries, each with its own publish_path and artifact. See Several artifacts from one node, below.",
            ],
            [
              "from",
              "The push step this pull mirrors, as <workflow>:<step> or a bare <step>. Its registry, publish_path and artifact are copied in, so the two can't drift apart; anything the pull sets itself wins.",
            ],
          ]}
        />
        <Pre>{`# .ciabatta/ciabatta.yaml — the registry, once
registries:
  nexus:
    type: nexus
    url: https://nexus.example.com
    repository: raw-hosted
    format: raw                         # raw (default) · npm · pypi

# .ciabatta/workflows/build.yaml
steps:
  - name: vendor
    kind: pull
    registry: nexus
    publish_path: "shared/proto/{CIABATTA_BRANCH}/{CIABATTA_COMMIT}/proto"
    artifact: vendor/proto

  - name: compile
    run: cargo build
    needs: [vendor]`}</Pre>

        <SubHeading>Several artifacts from one node: artifacts</SubHeading>
        <P>
          One pull node can fetch several things from the same registry. Instead
          of <C>publish_path</C> and <C>artifact</C>, give it an{" "}
          <C>artifacts:</C> list; each entry has its own <C>publish_path</C>{" "}
          (what to fetch, exactly as above — a raw file or folder, or an
          npm/PyPI package spec) and <C>artifact</C> (where it lands, defaulting
          to the step&apos;s directory):
        </P>
        <Pre>{`  - name: vendor
    kind: pull
    registry: nexus
    artifacts:
      - publish_path: "shared/proto/{CIABATTA_BRANCH}/{CIABATTA_COMMIT}/proto"
        artifact: vendor/proto
      - publish_path: "tools/protoc-gen/{PROTOC_GEN_VERSION}/protoc-gen"
        artifact: bin/protoc-gen
      - publish_path: "web/{CIABATTA_BRANCH}/{CIABATTA_COMMIT}/dist"
        artifact: vendor/web

  - name: compile
    run: cargo build
    needs: [vendor]          # everything in the list is there`}</Pre>
        <P>
          It logs in once and downloads the entries side by side, and the node
          fails if any of them does — so whatever <C>needs</C> it can count on
          all of them being there. Each entry goes through the pull cache on its
          own, so <C>--fetch-only</C>, <C>--prefetch</C> and working off the
          network treat it exactly like a node of its own; off the network,
          every entry the cache has is used, each with its own warning.
        </P>
        <Bullets
          items={[
            <>
              <strong>Pulling by branch</strong> probes the first entry whose{" "}
              <C>publish_path</C> names <C>{"{CIABATTA_COMMIT}"}</C>, and the
              commit it settles on is used for every entry — a list is usually
              what one push published at one commit.
            </>,
            <>
              <strong>
                With <C>from:</C>
              </strong>
              , only the registry is taken from the push; the list says what to
              fetch.
            </>,
            <>
              The list replaces <C>publish_path</C> and <C>artifact</C> rather
              than adding to them, so a step with both is refused. It is for
              pulls from Nexus, Artifactory, S3 and generic endpoints; a push
              publishes several files with a list of globs in{" "}
              <C>publish_path</C>, and Docker or ECR images each need a step of
              their own.
            </>,
          ]}
        />

        <SubHeading>How each format pulls</SubHeading>
        <FieldTable
          rows={[
            [
              "raw",
              "HTTP GET from <url>/repository/<repository>/<base_path>/<publish_path>. A folder comes back file by file, the way it was pushed. Nothing to install.",
            ],
            [
              "npm",
              "npm pack <package> --registry <repo>: the tarball, downloaded but not installed, without its dependencies. Needs npm on PATH.",
            ],
            [
              "pypi",
              "pip download <package> --no-deps: the wheel or sdist, not installed. Needs pip on PATH.",
            ],
          ]}
        />
        <P>
          Credentials come from <C>CIABATTA_&lt;NAME&gt;_USER</C> and{" "}
          <C>_PASS</C> (npm also takes <C>_TOKEN</C>), or the registry&apos;s{" "}
          <C>login_script</C>. They are checked before the run starts, with the
          rest of its variables.
        </P>

        <SubHeading>Pulling by branch</SubHeading>
        <P>
          When <C>publish_path</C> contains <C>{"{CIABATTA_COMMIT}"}</C> and
          that exact commit was never published — you have local commits, or CI
          skipped one — the pull walks your branch&apos;s history, newest first,
          and takes the most recent commit that was. The step&apos;s log says
          which. It needs the branch history, which a normal checkout has.
        </P>

        <SubHeading>Off the network: the pull cache</SubHeading>
        <P>
          Every pull from Nexus — and from Artifactory, S3 or a generic endpoint
          — goes through a pull cache on this machine,{" "}
          <C>~/.ciabatta/cache/pulls/</C> (or under <C>CIABATTA_CACHE_DIR</C>),
          shared by every project. The pull downloads into it and is copied into
          the tree from there, so it always holds the newest copy. When the
          registry can&apos;t be reached — off the VPN, on a plane, the login
          failing — the pull is served from that copy, and the log warns, in
          yellow, that it is using <strong>only</strong> the cache. With nothing
          cached, the pull fails as it always would. A pull by branch that
          can&apos;t reach the registry takes the newest commit on the branch
          the cache has. Docker and ECR images aren&apos;t kept here: the
          container engine keeps its own.
        </P>
        <P>
          <C>ciabatta cache clean --pulls</C> empties it — every project&apos;s
          copy, since it is shared — and leaves this project&apos;s build cache
          alone; plain <C>ciabatta cache clean</C> is the other way round.
        </P>

        <SubHeading>Fetching without building: --fetch-only</SubHeading>
        <P>
          To fill the cache ahead of time, run the workflow with{" "}
          <C>--fetch-only</C>. ciabatta looks at the graph and runs only its
          registry pulls, only into the cache: no build step, no push, and the
          working tree isn&apos;t touched. Every pull is tried even if one
          fails, and the command fails at the end if any did. A pull with its
          own <C>run</C>/<C>script</C> is listed and skipped.
        </P>
        <Pre>{`ciabatta build --fetch-only   # download what build pulls; run nothing else`}</Pre>

        <SubHeading>Fetching first: --prefetch</SubHeading>
        <P>
          <C>--prefetch</C> runs the whole workflow, but adds a node called{" "}
          <C>prefetch</C> to the front of the graph that fetches every registry
          pull before any other step starts. Every step that needed nothing now
          needs <C>prefetch</C>, so a registry that&apos;s down fails the run in
          the first second rather than twenty minutes in, at whichever pull
          happened to be last. The pull steps stay where they were and copy from
          what <C>prefetch</C> fetched, so nothing is downloaded twice.
        </P>
        <Pre>{`ciabatta build --prefetch --graph   # see where it goes

  wave 1 — runs in parallel
  └─ prefetch  [prefetch]
        Download what 1 registry pull(s) fetch into the pull cache, before anything else runs

  wave 2 — runs in parallel
  ├─ api:vendor  [pull]
  │     after prefetch
  └─ api:lint
        after prefetch

  wave 3 — runs in parallel
  └─ api:compile
        after api:vendor`}</Pre>
        <P>
          Off the network, <C>prefetch</C> doesn&apos;t stop the run over a pull
          the cache already has: it logs the same yellow &ldquo;using ONLY the
          cached copy&rdquo; warning and carries on, and the pull step copies
          that copy. It fails only for a pull with nothing cached — which is
          what <C>workspace.prefetch: true</C> needs to be safe to leave on.{" "}
          <C>--fetch-only</C> is stricter: refreshing the cache is its whole
          job, so a pull it can&apos;t reach fails it.
        </P>
        <P>
          The node fetches the pulls left after <C>--filter</C> and{" "}
          <C>--only</C>, never caches itself, and doesn&apos;t make anything
          behind it rebuild — the build cache ignores it. Background tasks and{" "}
          <C>after:</C> actions don&apos;t wait for it. A graph with no registry
          pulls gets no node. A step of your own called <C>prefetch</C> is
          refused while the flag is on: rename it, or pass <C>--no-prefetch</C>.
        </P>
        <P>
          To make it the default for every run of the workspace, set it in the
          root config:
        </P>
        <Pre>{`# .ciabatta/ciabatta.yaml
workspace:
  prefetch: true   # every run fetches first; --no-prefetch turns it off once`}</Pre>
        <P>
          Runs started here, in the app, follow the same setting, and{" "}
          <C>--gui</C> passes the flags on, so the browser draws the same graph
          the terminal did.
        </P>
      </>
    ),
  },
  {
    id: "running",
    group: "Start here",
    title: "Run it, and watch it run",
    body: (
      <>
        <Pre>{`ciabatta build                       # every package that defines build, in dependency order
ciabatta build test                  # both, as ONE graph — shared dependencies run once
ciabatta build --graph               # the resolved graph; runs nothing
ciabatta dry-run build --diff        # what would rebuild, and why
ciabatta build --gui                 # watch it here
ciabatta build --tui                 # watch it in the terminal
export CIABATTA_VIZ=tui              # …or make that the default for every run`}</Pre>
        <P>
          Any name that isn&apos;t one of ciabatta&apos;s own commands is a
          workflow name, which is why <C>ciabatta build</C> works. When a
          workflow&apos;s name collides with a command — <C>list</C>,{" "}
          <C>watch</C> — spell it <C>ciabatta workflow list</C>.
        </P>

        <SubHeading>Choosing how a run is shown</SubHeading>
        <P>
          Every run is shown one of three ways: <C>terminal</C> (plain progress,
          line by line), <C>tui</C> (the terminal UI below) or <C>gui</C> (this
          app). Set <C>CIABATTA_VIZ</C> in your shell profile to pick the
          default for every workflow you start; <C>--viz MODE</C>, <C>--tui</C>,{" "}
          <C>--gui</C> or <C>--no-tui</C> on one command overrides it for that
          run. Without either, runs print plain text.
        </P>
        <P>
          <C>CIABATTA_VIZ</C> only applies when someone is at the terminal.
          Piped, in CI, or when a step runs ciabatta itself, there is no screen
          for a TUI and nobody to open a browser for, so those runs print plain
          progress. An unknown value is an error rather than being quietly
          ignored.
        </P>

        <SubHeading>The terminal UI</SubHeading>
        <P>
          <C>--tui</C> lists every step of the run down the left, each with an
          emoji for where it has got to, and shows the selected step&apos;s
          output on the right. The top entry is the run itself, whose pane has
          every step&apos;s output interleaved.
        </P>
        <Pre>{`⏳ waiting      🔍 checking the cache   📥 restoring     🔄 running
❓ asking       ✅ done                  📦 cached        ⏩ skipped
🟡 failed as a warning                   ❌ failed        ⛔ not run
⚪ not needed (a recovery step nothing failed into)`}</Pre>
        <Bullets
          items={[
            <>
              <C>↑</C>/<C>↓</C> (or <C>k</C>/<C>j</C>) move between steps, wrapping
              round at either end;{" "}
              <C>g</C>/<C>G</C> jump to the top and bottom; <C>n</C> jumps to
              the next failed step, or with none, the next one that&apos;s
              running. Or click a step to go straight to it.
            </>,
            <>
              <strong>Output keeps its colours.</strong> Commands are told they
              may use colour, and what they print is drawn as they coloured it.
              Set <C>NO_COLOR</C> to turn that off.
            </>,
            <>
              <strong>The mouse wheel scrolls the output.</strong> Scrolling up
              stops following: new lines keep arriving below without moving what
              you&apos;re reading. Scroll back to the bottom, or press <C>f</C>{" "}
              (or <C>End</C>), to follow new output again; PgUp/PgDn page with
              the keyboard.
            </>,
            <>
              <strong>
                <C>c</C> selects text.
              </strong>{" "}
              The TUI takes the mouse for the wheel, so a drag would otherwise
              select nothing. <C>c</C> hands the mouse back to your terminal and
              draws the output on its own — no borders, no step list beside it —
              so a drag picks up exactly the lines you want and copies as usual.{" "}
              <C>↑</C>/<C>↓</C> scroll it meanwhile; <C>c</C>, <C>q</C> or Esc
              goes back. Holding Shift while dragging still works in most
              terminals, but takes the step list along.
            </>,
            <>
              <C>s</C> steps through the list&apos;s orders: run order; by name;
              and by name with completed steps last, where each one drops to the
              bottom as it finishes. Failures and warnings stay up with what is
              still to run.
            </>,
            <>
              <C>w</C> narrows the step list to give the output more room, and
              widens it again. Narrow, it drops the clocks and shows the end of
              a long name.
            </>,
            <>
              <C>e</C> (or <C>Tab</C>) swaps the output pane for the{" "}
              <strong>.env tab</strong>: the environment the run resolved —
              every variable it depends on, its value, and where that value came
              from (your terminal, which <C>.env</C> file, a defaults file), in
              the order the search consults them. Secrets are masked. It is the
              same report the plain view prints before a run, in the same
              colours — each source its own, a missing required variable in red;
              press <C>e</C> again, or pick a step, to go back to the output.{" "}
              <C>ciabatta env show</C> prints it without starting a run.
            </>,
            <>
              <strong>Questions are answered right there.</strong> When a step
              runs <C>ciabatta input</C>, or a recovery node wants a fix chosen,
              a banner appears above the steps, and everything else keeps
              working: you can read the logs before you answer. Press <C>a</C>{" "}
              or Enter, or click it, to open it. Then type the answer and press
              Enter (an empty line takes the default), <C>y</C>/<C>n</C> for a
              yes-or-no question, or <C>↑</C>/<C>↓</C> and Enter to pick a
              recovery option. While it is open it has the keyboard, <C>q</C>{" "}
              included: Esc puts it back in the banner, and Ctrl-C stops the
              run. Several questions queue, oldest first.
            </>,
            <>
              <C>q</C> while the run is going stops it, killing the steps in
              flight; press it again to leave without waiting. A run that
              succeeds closes itself after ten seconds unless you&apos;ve
              touched a key; one that fails stays open until you close it.
            </>,
            <>
              <strong>Notes land in the output, not over the screen.</strong>{" "}
              Something ciabatta says in passing — the remote cache being
              unreachable, a build it couldn&apos;t cache — goes into the
              run&apos;s output pane (once, however many steps run into it),
              rather than being printed across the TUI&apos;s drawing.
            </>,
            <>
              When the TUI closes it prints a summary — each step&apos;s
              outcome, any notes, and the last lines of any that failed — so it
              survives in your scrollback.
            </>,
          ]}
        />

        <SubHeading>Narrowing it down</SubHeading>
        <Pre>{`ciabatta test --filter tag:fast              # only steps tagged fast
ciabatta test --filter '!tag:flaky'         # everything except the flaky ones
ciabatta build --filter workspace:api       # one package's steps
ciabatta build --only api                   # start from api; its dependencies still come
ciabatta build --only api --solo        # …and don't follow them at all
cd packages/api && ciabatta build           # same as --only api; --all for everything`}</Pre>
        <P>
          Selectors are <C>tag:</C>, <C>workspace:</C> (alias <C>member:</C>),{" "}
          <C>kind:</C>, <C>owner:</C>, <C>step:</C>, or a bare word that
          searches all of them plus descriptions. A leading <C>!</C> excludes,
          and exclusions beat matches. Positive terms are OR&apos;d.
        </P>
        <Alert severity="warning" sx={{ my: 2, maxWidth: "78ch" }}>
          A filter <strong>prunes</strong> the graph rather than expanding a
          selection: the surviving steps run without the dependencies you
          filtered away, on the assumption those already happened. It is the
          fast debug loop, not how you build a fresh checkout. Ciabatta reports
          every dependency edge it cut, so this is never silent.
        </Alert>

        <SubHeading>Reading the Run page</SubHeading>
        <P>
          <Link to="/run">Run</Link> lists the selected project&apos;s runs —
          switching projects switches the list — and opening one gives you the
          flowchart and the logs side by side. The graph reads left to right:
        </P>
        <Bullets
          items={[
            <>
              <strong>
                Each column is a wave, and a wave runs in parallel.
              </strong>{" "}
              An arrow means &quot;comes after&quot;; every step whose
              dependencies are met starts at once, up to <C>--jobs</C> (the CPU
              count by default), and the next starts as soon as one finishes.
              Against the CPU count, a step that has used next to no CPU for
              three seconds doesn&apos;t count, so dev servers that are up make
              room for more; nor does one that only waits for work done
              elsewhere, like a <C>docker build</C>. A limit you set yourself
              counts every running step.
              Edges that skip columns are routed down lanes of their own, so a
              line crossing a node never means the two are connected.
            </>,
            <>
              <strong>Waves fold.</strong> On the Workspace page&apos;s list
              view, click a wave&apos;s heading to fold it to one line naming
              its steps; <strong>Collapse all waves</strong> and{" "}
              <strong>Expand all</strong> do every wave at once. In{" "}
              <C>--graph --tui</C>, <C>←</C>/<C>h</C> folds the wave under the
              cursor, <C>→</C>/<C>l</C>/Enter opens it, and <C>z</C> folds or
              opens them all.
            </>,
            <>
              <strong>Boxes on this page move and resize.</strong> Drag a box by
              its title bar; pull its left, right or bottom edge (they light up
              under the pointer) or a bottom corner to resize it.{" "}
              <strong>Reset layout</strong> puts them back.
            </>,
            <>
              <strong>
                A cache icon on a node means it used its cached version
              </strong>{" "}
              — already up to date, restored locally, or (a cloud) restored from
              the remote cache. Click the icon for the entry it used: when it
              was built, when it was last used, what it holds, and the build
              time it saved.
            </>,
            <>
              <strong>The icon on a node is its status</strong> — not started,
              running, succeeded, failed, skipped. A dashed border is a recovery
              branch, which only runs if something fails.
            </>,
            <>
              <strong>Dashed edges are dependencies rather than order</strong>:
              the <strong>Environment</strong> and <strong>Files</strong>{" "}
              toggles draw the variables and file sets feeding each step, in
              columns of their own on the left.
            </>,
            <>
              <strong>Click a node to focus it.</strong> A step lights what it
              waits for; a variable or file set lights every step that touches
              it — &quot;who reads DATABASE_URL?&quot; answered by dimming
              everything that doesn&apos;t.
            </>,
            <>
              <strong>Execution order</strong> numbers each node with its place
              in the sequence the engine actually takes.
            </>,
          ]}
        />

        <SubHeading>Why didn&apos;t that use the cache?</SubHeading>
        <P>
          <strong>Inspect cache</strong>, in a run&apos;s header, switches the
          graph to what the cache made of every step. Each node says it in a
          line — reused, missed and why, not cached, or <em>blocked by</em> an
          upstream step — and is outlined in that colour. The wire along which
          an upstream step held another back is drawn red, labelled{" "}
          <em>blocks cache</em>. Above the graph, a summary lists the steps
          holding others back first, since those cost a rebuild on every run and
          drag everything behind them along.
        </P>
        <P>
          Click a step for the full report: its key, the inputs and variables it
          keyed on, the fingerprint of each upstream step it depends on (and
          which ran without accounting for its outputs), the last build it was
          compared against, every file that moved since, what was stored
          afterwards and whether it reached the remote cache — and a line for
          each thing to change. The switch is remembered, so the next run — the
          one checking whether the fix worked — opens in the same mode.
        </P>
        <Bullets
          items={[
            <>
              <strong>Blocked by an upstream step</strong>: that step declares
              no <C>cache.outputs</C>. Give it some, or{" "}
              <C>cache.no_outputs: true</C> if it writes nothing this step
              reads.
            </>,
            <>
              <strong>An upstream step produced different outputs</strong> while
              its own inputs didn&apos;t change: its build isn&apos;t
              reproducible — usually a timestamp or build id written into a
              file.
            </>,
            <>
              <strong>
                A changed input that is also this step&apos;s own output
              </strong>
              : every build changes its own key. Add it to <C>cache.exclude</C>.
            </>,
            <>
              <strong>
                Key changed, but no input, variable or upstream did
              </strong>
              : the command, the enabled <C>CIABATTA_FEAT_*</C> features, or the
              ciabatta version did.
            </>,
          ]}
        />

        <SubHeading>Recreate, re-run, and full screen</SubHeading>
        <Bullets
          items={[
            <>
              <strong>Recreate</strong> opens the run as the commands that
              reproduce it: the <C>cd</C> into each package, the variables each
              step sets, and the exact command the engine handed to the shell —
              with the step in flight marked, so it doubles as a position report
              while the run is going. Every line has its own copy button, for
              re-running one step by hand, and there is one for the whole
              sequence.
            </>,
            <>
              <strong>Run again</strong> starts the same run once it has
              finished: same workflows, same filters, same flags. The graph is
              compiled fresh, so it picks up whatever changed on disk. Variables
              you typed into the missing-variable prompt are never stored, so it
              may ask for those again.
            </>,
            <>
              <strong>Re-run from failed</strong> appears on a run that failed
              or was stopped. It starts the run again without repeating the
              steps that passed: they are carried over and marked{" "}
              <em>passed in run #N</em>, and the failed step and everything
              after it run. Background tasks start again and after actions run
              again, because this run needs them too. The graph is compiled
              fresh, so fixing the workflow file works: a step whose command
              changed runs again, and so does whatever follows it. A change on
              disk that an earlier step would have reacted to can&apos;t be
              seen; use Run again when those steps need repeating. In a
              terminal, add <C>--from-failed</C> to the same command.
            </>,
            <>
              <strong>Full screen</strong> on the log pane gives the output the
              whole window — Escape comes back. Wrapping and follow-the-tail are
              next to it.
            </>,
          ]}
        />

        <SubHeading>Restart what changes: --respawn</SubHeading>
        <Pre>{`ciabatta build --respawn             # run it, then keep it fresh until Ctrl-C
ciabatta dev --respawn --gui         # the same, watched here`}</Pre>
        <P>
          A step&apos;s <C>cache.inputs</C> already say exactly which files it
          reads — they are what its cache key is made of. With{" "}
          <C>--respawn</C>, the run watches those same files, and when one
          changes it restarts just the part of the graph that reads it:
        </P>
        <Bullets
          items={[
            <>
              A step that is <strong>running</strong> is cut short and started
              again, so it never finishes on sources that are already out of
              date.
            </>,
            <>
              A step that has <strong>finished</strong> — passed, failed, or
              served from the cache — goes back to pending, and so does
              everything downstream of it. They run again in order, exactly as
              they did the first time; the cache still decides about each one,
              so an edit that is undone again is a cache hit.
            </>,
            <>
              A <strong>background</strong> task is restarted in place — a dev
              server picks up the change, and nothing else moves.
            </>,
            <>
              A step that hasn&apos;t <strong>started</strong> needs nothing: it
              reads the new files when it gets there.
            </>,
          ]}
        />
        <P>
          Restarted steps show as <em>↻ respawned</em> in their log, with the
          file that set them off. Once the graph has settled the run stays up
          and says it is watching; a failed step doesn&apos;t end it either —
          fix the file and save, and it runs again. Ctrl-C (or Stop on the run
          page) ends it: a run stopped while everything stood passed counts as
          a success.
        </P>
        <P>
          Only steps with <C>cache.inputs</C> are watched — without them
          there&apos;s nothing to say what a step reads — but every step still
          reruns when something upstream of it does. Files any step declares as{" "}
          <C>cache.outputs</C> are never watched, so a build that writes into
          its own input globs can&apos;t restart itself forever. Changes are
          picked up within about a second, and a burst of writes (a{" "}
          <C>git checkout</C>, a formatter) restarts each step once.{" "}
          <C>--respawn</C> can&apos;t be combined with <C>--dry-run</C>,{" "}
          <C>--graph</C>, <C>--fetch-only</C>, <C>--offload</C> or{" "}
          <C>--authoritative</C>.
        </P>

        <SubHeading>History, and how long it&apos;s kept</SubHeading>
        <P>
          Runs and their logs are written to <C>~/.ciabatta/runs/</C>, so they
          survive restarting the daemon, rebooting, and upgrading ciabatta. A
          run interrupted by the daemon going away comes back marked{" "}
          <em>stopped</em> rather than pretending to still be running.
        </P>
        <P>
          <strong>Keep run logs</strong> on the Run page sets how long a
          finished run is kept — one day, a week (the default), thirty days, or
          forever. Shortening it deletes what it just made stale, immediately.
          The bin icon on a run deletes that one; a run still going has to be
          stopped first.
        </P>

        <SubHeading>Tag runs to find them again</SubHeading>
        <P>
          Each run in the list, and the header of a run&apos;s own page, has a
          tag icon. Click it, type a tag (<C>nightly</C>, <C>release-candidate</C>
          , <C>flaky-repro</C>), and press Enter. A run can carry as many tags
          as you like. The ✕ on a chip removes it. Tags are saved with the run,
          so they survive a daemon restart, and they expire with the run.
        </P>
        <P>
          <strong>Filter by tag</strong> above the list shows only the runs
          that carry every tag you pick. Clicking a tag chip on a run adds it
          to the filter. Tags ignore case: <C>Nightly</C> and <C>nightly</C>{" "}
          are the same tag. Watch sessions are tagged the same way, on the
          Watch page.
        </P>
        <SubHeading>Edit the graph</SubHeading>
        <P>
          <strong>Edit graph</strong> in a run&apos;s header switches its graph
          into edit mode, showing the workflows as their files declare them.
          Click a step, then:
        </P>
        <Bullets
          items={[
            <>
              <strong>Remove step</strong> takes it out of its workflow.
              Whatever needed it now needs what it needed, so the order around
              the gap holds. A step that another step&apos;s <C>on_error</C> or{" "}
              <C>retry</C> routes to can&apos;t be removed on its own.
            </>,
            <>
              The <strong>×</strong> on a dependency drops it, from the
              step&apos;s <C>needs</C> or from the workflow&apos;s own.
            </>,
            <>
              <strong>Make a workflow wait for this one</strong> goes the other
              way: it adds this workflow to another one&apos;s <C>needs</C>.{" "}
              <strong>Waits for this workflow</strong> lists who already does,
              and its <strong>×</strong> undoes one.
            </>,
            <>
              <strong>Add a dependency</strong> searches every target there is:
              another step of the same workflow (added to the step&apos;s{" "}
              <C>needs</C>), or another sub-workspace&apos;s workflow, which the{" "}
              <em>whole</em> workflow then waits for (added to the
              workflow&apos;s <C>needs</C>). Anything that would make a cycle
              isn&apos;t offered.
            </>,
          ]}
        />
        <P>
          Steps stay where they are while you edit. One only moves when it has
          to: to the right when something it needs now comes level with it or
          later, or up or down to make room for a new wire. The view pans only
          if a step that moved went off the edge.
        </P>
        <P>
          Nothing is written until <strong>Save</strong>. The changes are listed
          beside the graph until then, and <strong>Discard changes</strong> puts
          the graph back. Save writes each workflow file exactly as shown, so a
          dependency you removed really is gone. It touches only the lines that
          change, keeping comments and key order, and checks every file reads
          back as shown before writing any of them. Run again to use the new
          graph.
        </P>
        <SubHeading>Find what dangles</SubHeading>
        <P>
          <C>ciabatta self graph</C> — or <strong>Whole graph</strong> on the{" "}
          <Link to="/workspace">Workspace</Link> page — draws every workflow in
          the workspace as one graph, in the same editor, to find the processes
          that may not be needed any more. It prints what it finds and opens the{" "}
          <Link to="/graph">Whole graph</Link> page, where those nodes are drawn
          in amber and listed beside the graph; click one to jump to it.
        </P>
        <Bullets
          items={[
            <>
              A <strong>dangling workflow</strong> is one nothing connects to:
              it names no other workflow in <C>needs</C>, <C>background</C> or{" "}
              <C>after</C> (and its package&apos;s <C>depends_on</C> brings none
              in), no other workflow names it, and no other package has a
              workflow of the same name to run alongside under{" "}
              <C>ciabatta &lt;name&gt;</C>.
            </>,
            <>
              A <strong>loose step</strong> is one its workflow leaves unordered
              while ordering the rest: it needs nothing and nothing needs it,
              and it isn&apos;t a recovery or background step or part of an{" "}
              <C>on_error</C> / <C>retry</C> route. A workflow whose steps are
              all independent isn&apos;t flagged.
            </>,
          ]}
        />
        <P>
          Connect one the way you would on a run — add a dependency, or make
          another workflow wait for it — and its mark clears straight away; Save
          writes the change as above. Workflows run as an <C>after</C> action
          are drawn after the workflow that runs them.
          <C>ciabatta self graph --json</C> prints the report without opening
          anything.
        </P>
        <Alert severity="info" sx={{ my: 2 }}>
          Only <C>.ciabatta/workflows/&lt;name&gt;.yaml</C> files can be edited
          here. A workflow written inside a <C>ciabatta.yaml</C>, or in TOML, is
          shown with the reason it&apos;s locked, and{" "}
          <C>[workspace] depends_on</C> is shown but lives in the
          sub-workspace&apos;s config.
        </Alert>
      </>
    ),
  },
  {
    id: "asking",
    group: "Start here",
    title: "Ask for a value mid-run",
    body: (
      <>
        <P>
          Some steps need a person: which environment to deploy to, a one-time
          code, a yes before something irreversible. A step&apos;s script asks
          with <C>ciabatta input</C>, and the answer comes back on stdout:
        </P>
        <Pre>{`#!/usr/bin/env bash
set -euo pipefail

region=$(ciabatta input "Which region should this deploy to?" \\
  --details "The stack is created in this region. Pick the one closest to the customers." \\
  --default us-east-1 \\
  --env DEPLOY_REGION)

confirm=$(ciabatta input "Type the stack name to confirm" --timeout 2m)
token=$(ciabatta input "One-time code" --secret)

# No value, just a go-ahead: Enter in the terminal, a Continue button here.
ciabatta input "Flip the maintenance switch, then continue" --enter

echo "deploying to $region"`}</Pre>
        <P>Where the question goes depends on who is watching the run:</P>
        <Bullets
          items={[
            <>
              <strong>A terminal</strong> (<C>ciabatta deploy</C>): the prompt
              appears under the run with a live countdown. Output from other
              steps is held back until you answer, so it can&apos;t scribble
              over what you&apos;re typing; the steps themselves keep running.
              Enter on an empty line takes the default. Ctrl-C stops the run.
            </>,
            <>
              <strong>This app</strong> (<C>ciabatta deploy --gui</C>, or a run
              started from the Run page): a banner appears at the top of
              whatever page you&apos;re on, with the question and the countdown,
              and stays there as you scroll and move around. It doesn&apos;t
              take the page away, so you can read the logs first. Click it to
              answer, which shows its details and which step and run are asking;
              click again or press Escape to come back to it later, with what
              you typed kept. Because the question lives in the daemon,
              reloading the page brings it straight back. Several questions
              queue, oldest first. <strong>Cancel</strong>, after a
              confirmation, stops the whole run: the asking step is killed and
              nothing further starts.
            </>,
            <>
              <strong>The terminal UI</strong> (<C>ciabatta deploy --tui</C>): a
              box opens over the output with the question, its details and the
              countdown. Type the answer and press Enter; <C>y</C> or <C>n</C>{" "}
              answers a yes-or-no question on the key. While it is up it has the
              keyboard; Esc stops the run.
            </>,
            <>
              <strong>Nobody</strong> (CI, piped output): the question settles
              immediately on its <C>--default</C>. Without one, the step fails
              with a message naming the variable to set.
            </>,
          ]}
        />

        <SubHeading>Waiting for a go-ahead</SubHeading>
        <P>
          <C>--enter</C> asks for nothing but a nod: the terminal waits for
          Enter, and this app shows the question with a single{" "}
          <strong>Continue</strong> button instead of a text field. It prints
          nothing, so call it on its own rather than inside <C>$(…)</C>. A
          go-ahead that times out, or that nobody can see (CI), carries on
          rather than failing the step — add <C>--default</C> only if you want
          to say otherwise in the log.
        </P>

        <SubHeading>Yes or no</SubHeading>
        <P>
          <C>--yes-no</C> (or <C>--confirm</C>) asks a yes-or-no question:{" "}
          <strong>Yes</strong> and <strong>No</strong> buttons in this app,{" "}
          <C>[y/n]</C> in a terminal. Whatever is typed — <C>yes</C>, <C>Y</C>,{" "}
          <C>true</C>, <C>no</C>, <C>0</C> — the answer printed is always{" "}
          <C>y</C> or <C>n</C>, so the script tests one value. <C>--default</C>{" "}
          and <C>--env</C> take the same spellings; anything else is asked again
          in a terminal and refused by the dialog.
        </P>
        <Pre>{`if [ "$(ciabatta input "Run the migrations too?" --yes-no --default n)" = y ]; then
  ./migrate.sh
fi`}</Pre>

        <SubHeading>Asking from Python</SubHeading>
        <P>
          A step written in Python asks with a function call. The library is
          built into the binary — <C>ciabatta python install</C> pip-installs it
          into <C>python3</C> (or <C>--python path/to/python</C>, and anything
          after <C>--</C> goes to pip), and{" "}
          <C>ciabatta python wheel --out dist</C> writes the wheel to install
          yourself. Every release download (the <C>.tar.gz</C> and <C>.zip</C>{" "}
          archives) carries the same wheel next to the binary, and it is on the
          website too:{" "}
          <C>
            pip install ciabatta-py --find-links
            https://forsyth-creations.github.io/Ciabatta/python/
          </C>
          . One pure-Python wheel, standard library only, for Python 3.9 and
          newer on Linux, macOS and Windows.
        </P>
        <P>
          The distribution is named <C>ciabatta-py</C> — that is what{" "}
          <C>pip install</C>, <C>pip show</C> and <C>pip uninstall</C> take —
          and the module is still imported as <C>import ciabatta</C>. Before
          0.7.4 the distribution was called <C>ciabatta</C>; if an older one is
          installed, <C>pip uninstall ciabatta</C> first so the two don&apos;t
          both claim the module.
        </P>
        <Pre>{`import ciabatta

region = ciabatta.input("Which region?", default="us-east-1", env="DEPLOY_REGION")
token = ciabatta.input("One-time code", secret=True, timeout="2m")
if ciabatta.confirm("Deploy to production?", default=False):   # True / False
    ...
ciabatta.pause("Flip the maintenance switch, then continue")`}</Pre>
        <P>
          Inside a run, the question goes wherever <C>ciabatta input</C>&apos;s
          would — this app&apos;s dialog or the terminal. Outside one it asks on
          the terminal. No answer and no default raises{" "}
          <C>ciabatta.InputError</C>. Each question flushes what the script
          printed before it, so its lead-in comes first without{" "}
          <C>PYTHONUNBUFFERED</C>. (Before 0.7.5, outside a run, the prompt
          itself didn&apos;t show at all.)
        </P>

        <SubHeading>Answering from a variable</SubHeading>
        <P>
          <C>--env DEPLOY_REGION</C> makes the question optional: when{" "}
          <C>DEPLOY_REGION</C> is set and not empty — in the shell, the
          workspace&apos;s <C>.env</C>, an env profile, or{" "}
          <C>-e DEPLOY_REGION=eu-west-1</C> — its value is the answer and nobody
          is asked. That is how the same workflow runs interactively on a laptop
          and unattended in CI.
        </P>

        <SubHeading>How long a question waits</SubHeading>
        <P>
          By default, forever. Set a limit for the whole workspace in the root{" "}
          <C>.ciabatta/ciabatta.yaml</C>, or per question with <C>--timeout</C>:
        </P>
        <Pre>{`workspace:
  input_timeout: 5m      # 30s, 5m, 1h30m; 0 or "none" waits forever`}</Pre>
        <P>
          When the time runs out the question takes its <C>--default</C>; a
          question with no default fails its step. Every answer — or the timeout
          — is written to the step&apos;s log as <C>input: …</C>, with secrets
          masked.
        </P>
        <Alert severity="info" sx={{ my: 2, maxWidth: "78ch" }}>
          Outside a run, <C>ciabatta input</C> asks on the terminal it&apos;s
          run from, or reads one line from stdin when that&apos;s piped — so a
          script that uses it still works when you run it by hand.
        </Alert>
      </>
    ),
  },
  {
    id: "concurrency",
    group: "Start here",
    title: "Limit how many runs go at once",
    body: (
      <>
        <P>
          Two terminals and the daemon can all start runs of the same workspace,
          and on a laptop three parallel builds can be two too many. So by
          default a workspace runs <strong>one workflow at a time</strong> on
          each machine. Change it in the root <C>.ciabatta/ciabatta.yaml</C>:
        </P>
        <Pre>{`workspace:
  max_concurrent_runs: 2   # unset: 1 · 0: no limit`}</Pre>
        <P>
          The limit is per workspace, per machine, and counts every kind of run
          — plain terminal, <C>--tui</C>, <C>--gui</C> and runs started here. A
          run past the limit waits for a slot before its first step, saying so
          in its log (
          <C>waiting for a run slot: this workspace allows 2 runs at a time…</C>
          ), and starts as soon as one finishes. Stopping a waiting run ends the
          wait. Dry runs don&apos;t take a slot, and a run started by another
          run&apos;s step — a script that calls <C>ciabatta test</C> — shares
          its parent&apos;s slot rather than waiting on it.
        </P>
        <P>
          To start one run now regardless, pass <C>--start-anyway</C>: it skips
          the wait and takes no slot, so it doesn&apos;t hold up anyone else
          either. The waiting message suggests it.
        </P>
        <P>
          Slots are file locks under <C>~/.ciabatta/run-slots/</C>, which the
          operating system releases when their holder exits — so a run that was
          killed, or a daemon that crashed, can&apos;t leave a slot taken. This
          is separate from <C>--jobs</C>, which limits how many steps one run
          executes side by side.
        </P>
        <P>
          The waiting message names the run holding the slot — its workflow, pid
          and when it took it. A step is finished when its command exits, even
          if it started something in the background (<C>server &amp;</C>):
          ciabatta reads that process&apos;s output for one more second, notes{" "}
          <C>
            a process this command started in the background is still running
          </C>
          , and moves on, leaving it running.
        </P>
        <Alert severity="info" sx={{ my: 2 }}>
          If a run is waiting on a slot that nothing should be holding, run{" "}
          <C>ciabatta self reset</C>. It stops the daemon and every run that
          still holds a slot, along with whatever they started, then clears the
          slot files. The daemon starts again the next time something needs it.
        </Alert>
      </>
    ),
  },
  {
    id: "tips",
    group: "Start here",
    title: "Common tips",
    body: (
      <>
        <P>The things that bite people, in the order they usually bite:</P>
        <Bullets
          items={[
            <>
              <strong>Cache paths are relative to the workspace root</strong>,
              not to the file you&apos;re writing them in. Let{" "}
              <C>ciabatta cache init</C> write them, then check with{" "}
              <C>ciabatta why &lt;step&gt; --all</C>.
            </>,
            <>
              <strong>
                A step with no outputs holds back every step after it.
              </strong>{" "}
              If a <C>lint</C> or <C>test</C> sits upstream of your build, mark
              it <C>cache.no_outputs: true</C>, or the build will never be
              reused. Cache inspect mode on the run&apos;s page points these
              out.
            </>,
            <>
              <strong>Check what the cache is hashing.</strong> In cache inspect
              mode each node shows the start of its key, and clicking a step
              lists every input and output behind that key with its SHA-256 —
              the value <C>sha256sum</C> prints — with a copy button that
              produces a <C>sha256sum -c</C> file.
            </>,
            <>
              <strong>
                Workspace names can&apos;t contain <C>:</C>
              </strong>{" "}
              — it&apos;s how steps and sub-workflows are addressed (
              <C>api:compile</C>), so <C>api:v2</C> would be ambiguous. Ciabatta
              refuses the name and suggests one; a directory with a colon in it
              needs an explicit <C>workspace.name</C>.
            </>,
            <>
              <strong>Exclude your own output.</strong> A build that writes into
              a directory its own <C>inputs</C> match will invalidate itself
              every single run.
            </>,
            <>
              <strong>
                An incomplete <C>inputs</C> list is worse than none.
              </strong>{" "}
              Prove it with <C>ciabatta build --authoritative</C> before you
              rely on the cache in CI.
            </>,
            <>
              <strong>
                A step&apos;s <C>needs</C> names steps in the same file.
              </strong>{" "}
              Depending on another package is the workflow&apos;s <C>needs:</C>,
              or the package&apos;s <C>workspace.depends_on</C>. This is the
              most common &quot;why doesn&apos;t it wait for that?&quot;.
            </>,
            <>
              <strong>Declare the variables your output depends on</strong> in
              the workflow&apos;s <C>env</C> or <C>required_env</C> — both key
              the cache. The Run page flags every variable a step reads without
              declaring — that list is your to-do.
            </>,
            <>
              <strong>
                Commit <C>.env.example</C>, never <C>.env</C>.
              </strong>{" "}
              Point <C>workspace.env_default</C> at it and a fresh checkout
              generates the file on the first run instead of failing.
            </>,
            <>
              <strong>
                Use <C>required_env</C> freely.
              </strong>{" "}
              Failing in one second with a name beats failing in fifteen minutes
              with a stack trace.
            </>,
            <>
              <strong>
                Put a <C>timeout</C> on anything that touches a network.
              </strong>{" "}
              A step that hangs holds the whole branch; a step that times out is
              killed, reported, and the rest of the graph carries on.
            </>,
            <>
              <strong>
                <C>--filter</C> prunes, it doesn&apos;t select.
              </strong>{" "}
              Great for the inner loop, wrong for a fresh checkout.
            </>,
            <>
              <strong>
                Steps run through <C>sh -e -c</C>, from their own package
                directory
              </strong>{" "}
              — so <C>./scripts/x.sh</C> means the one in that package. Set{" "}
              <C>cwd</C> to move it, and remember each step starts in a new
              shell: a <C>cd</C> in one doesn&apos;t carry to the next. The{" "}
              <C>-e</C> means a multi-line <C>run</C> stops, and the step fails,
              at the first line that fails; end a line with <C>|| true</C> if
              it&apos;s allowed to.
            </>,
            <>
              <strong>Name things for the filter you&apos;ll want.</strong>{" "}
              <C>tags: [fast]</C> on the cheap tests today is{" "}
              <C>--filter tag:fast</C> every day after.
            </>,
            <>
              <strong>
                Write the <C>description</C> and the <C>owner</C>.
              </strong>{" "}
              They are what <C>ciabatta list -s payments</C> searches, and the
              difference between a workflow somebody can delete safely and one
              nobody dares touch.
            </>,
            <>
              <strong>A step can&apos;t read your keyboard.</strong> Each step
              runs in a process group of its own (so stopping it stops
              everything it started), and its stdin is empty. A command that
              stops to ask — <C>read</C>, <C>apt install</C> without <C>-y</C>,
              a login that wants a password — gets end-of-file at once and fails
              or takes its default, rather than freezing the run. Pass the flag
              that makes it non-interactive, or ask with <C>ciabatta input</C>,
              which works in every view. A prompt it prints without a newline
              still shows up in the log.
            </>,
            <>
              <strong>Ctrl-C stops the whole run.</strong> Because each step has
              its own process group, the terminal&apos;s Ctrl-C reaches only
              ciabatta — so ciabatta catches it (and SIGTERM, and the SIGHUP of
              a closed terminal) and stops the run the way the TUI&apos;s stop
              key does: every running step&apos;s group is killed, dev servers
              included, and nothing further starts. A second Ctrl-C while it is
              unwinding exits at once. Nothing is left holding a port for the
              next run to trip over.
            </>,
            <>
              <strong>Output arrives late, in bursts?</strong> A step&apos;s
              output is a pipe, not a terminal, and some programs buffer a pipe
              in big blocks. Ciabatta sets <C>PYTHONUNBUFFERED=1</C> for Python;
              for a C program, run it as <C>stdbuf -oL cmd</C>. Many tools also
              have a flag of their own (<C>grep --line-buffered</C>). A tool
              that prints less into a pipe can have a terminal instead:{" "}
              <C>tty: true</C>.
            </>,
            <>
              <strong>
                <C>stderr</C> isn&apos;t an error.
              </strong>{" "}
              Lines a step writes to stderr are tagged with a quiet{" "}
              <C>stderr</C> marker in the logs here (<C>[stderr]</C> in the
              terminal), because that is the stream they came from — not because
              anything went wrong. Compilers, bundlers, <C>git</C> and most
              loggers (Python&apos;s <C>logging</C>, Node&apos;s{" "}
              <C>console.error</C>) write progress and warnings there as a
              matter of course. Whether a step failed is its exit status, shown
              on the step itself.
            </>,
            <>
              <strong>
                Hanging? Run it with <C>CIABATTA_DEBUG=1</C>
              </strong>{" "}
              (or <C>--debug</C>). Every step&apos;s start, exit and cache
              decision is logged, and every 30 seconds the log says which steps
              are still going and for how long. A command that prints nothing
              for 30 seconds gets its whole process tree written down — each
              process&apos;s state, what the kernel says it is blocked in, and
              its command line — which tells a slow build from one waiting on
              something. It all goes to stderr and is appended to{" "}
              <C>~/.ciabatta/debug.log</C>, which survives the Ctrl-C that
              usually ends a hang (with <C>--tui</C>, only the file: the screen
              is the TUI&apos;s). A daemon started with it set logs at debug
              level to <C>~/.ciabatta/daemon.log</C>.{" "}
              <C>CIABATTA_LOG=ciabatta=trace</C> overrides the level outright.
            </>,
            <>
              <strong>Stuck? Ask it.</strong> <C>ciabatta why &lt;target&gt;</C>{" "}
              for one step, <C>ciabatta dry-run &lt;workflow&gt; --diff</C> for
              the whole run, and <C>ciabatta config show</C> for what it thinks
              your configuration says.
            </>,
          ]}
        />
      </>
    ),
  },
  {
    id: "commands",
    group: "Reference",
    title: "Command reference",
    body: (
      <>
        <P>
          What ciabatta can run. You are usually reading this page{" "}
          <em>because</em> the next thing you want to do happens in a terminal,
          so the reference lives here as well as in <C>--help</C> — which
          remains the exhaustive list for any one command.
        </P>
        <CommandReference />
      </>
    ),
  },
  {
    id: "editors",
    group: "Reference",
    title: "Editors",
    body: <EditorSetup />,
  },
  {
    id: "app",
    group: "Reference",
    title: "The rest of the app",
    body: (
      <>
        <P>
          One daemon, one web app. Every view is a real URL you can bookmark or
          paste to a colleague on the same machine, and the daemon owns the work
          rather than the terminal that asked for it: a watch session, a run,
          and a serial capture all outlive the command that started them and the
          tab that is watching them.
        </P>

        <SubHeading>Where it lives: oven.localhost</SubHeading>
        <P>
          The web app is at <C>http://oven.localhost</C>. There is nothing to
          set up for the name: every <C>*.localhost</C> name resolves to this
          machine by itself — browsers and curl do it, on Linux, macOS and
          Windows — so there is no hosts-file entry to add and nothing that
          needs root or admin. <C>.local</C> is avoided on purpose: it belongs
          to mDNS/Bonjour, and a hosts entry for it can be slow or ignored. For
          a browser that doesn&apos;t resolve <C>*.localhost</C>, set{" "}
          <C>CIABATTA_WEB_HOST=127.0.0.1</C>.
        </P>
        <P>
          There&apos;s no port to remember because the daemon asks for{" "}
          <strong>port 80</strong> first. When it can&apos;t have it, it falls
          back to <strong>8099</strong> (<C>http://oven.localhost:8099</C>), and
          the command that started it says why, once:
        </P>
        <FieldTable
          rows={[
            [
              "Linux",
              'Ports below 1024 are root\'s. Allow ciabatta once — again after each upgrade, since a new binary loses it — then restart: sudo setcap cap_net_bind_service=+ep "$(which ciabatta)" && ciabatta daemon restart',
            ],
            [
              "macOS",
              "Allowed as is, unless something else already has port 80.",
            ],
            [
              "Windows",
              "Allowed as is, unless something else has reserved port 80 — netsh http show servicestate lists who.",
            ],
          ]}
        />
        <P>
          <C>ciabatta daemon status</C> prints the address it ended up on, and
          the reason when it isn&apos;t 80. <C>CIABATTA_DAEMON_PORT</C>, or{" "}
          <C>-p</C> on any command, pins a port instead; then only that one is
          tried.
        </P>
        <Bullets
          items={[
            <>
              <strong>
                <Link to="/">Projects</Link>
              </strong>{" "}
              — the logo&apos;s page: every checkout the daemon knows, to pick
              one, and the global todo list.
            </>,
            <>
              <strong>
                <Link to="/dashboard">Dashboard</Link>
              </strong>{" "}
              — the selected project at a glance: runs in progress, watch
              sessions, open todos, what the cache holds, and the README.
            </>,
            <>
              <strong>
                <Link to="/readme">README</Link>
              </strong>{" "}
              — the project&apos;s <C>README.md</C>, rendered.
            </>,
            <>
              <strong>
                <Link to="/workspace">Workspace</Link>
              </strong>{" "}
              — every package, its workflows, owners and dependencies. Graph a
              workflow to see it compiled across every package, drawn like a
              run&apos;s flowchart with what the cache would do at each step (or
              switch to List for every node&apos;s details at once). The visual
              answer to <C>ciabatta list</C>, and where a workflow nobody has
              run for a month is flagged as stale.
            </>,
            <>
              <strong>
                <Link to="/graph">Whole graph</Link>
              </strong>{" "}
              — the Workspace page&apos;s <strong>Whole graph</strong> button,
              or <C>ciabatta self graph</C>: every workflow in one editable
              graph, with the dangling ones marked. See{" "}
              <a href="#running">Find what dangles</a>.
            </>,
            <>
              <strong>
                <Link to="/cache">Cache</Link>
              </strong>{" "}
              — what is stored, what it saved you, and for a rebuild the diff
              that caused it. The Remote tab is the shared cache, if you have
              one: when it was last used and saved to, what is worth fixing, and
              this project&apos;s targets ranked by how often they miss.
            </>,
            <>
              <strong>
                <Link to="/watch">Watch</Link>
              </strong>{" "}
              — <C>ciabatta watch &lt;command&gt;</C> streams any long-running
              command here, so Ctrl-C detaches instead of killing it. Sessions
              and their output are kept in <C>~/.ciabatta/watch/sessions/</C>,
              so they survive restarting the daemon. One the restart cut short
              comes back marked <em>interrupted</em>, with everything it printed
              up to then. Finished sessions expire on the run history&apos;s{" "}
              <strong>Keep run logs</strong> setting, checked when the daemon
              starts. Use the tag icon on a session to tag it, and{" "}
              <strong>Filter by tag</strong> to find it again. Discarding a
              session deletes it for good.
            </>,
            <>
              <strong>
                <Link to="/analyze">Analyze</Link>
              </strong>{" "}
              — the codebase&apos;s own dependency graph from{" "}
              <C>ciabatta analyze</C>, optionally with known vulnerabilities
              from the OSV database.
            </>,
            <>
              <strong>
                <Link to="/ai">AI</Link>
              </strong>{" "}
              — the assistant&apos;s live mind map of this codebase. Set it up
              with <C>ciabatta ai setup</C>; talk to it with <C>ciabatta ai</C>.
            </>,
            <>
              <strong>
                <Link to="/todo">Todo</Link>
              </strong>{" "}
              — the task list. Global rather than per-checkout, but each task
              remembers the project it belongs to.
            </>,
            <>
              <strong>Project switcher</strong> (top bar) — everything except
              Todo is per-checkout, and this decides which one. Projects
              register themselves the first time you run a ciabatta command
              inside them, or with <C>ciabatta register</C>.
            </>,
            <>
              <strong>Health chip</strong> — polls <C>/api/health</C> every ten
              seconds. Red means the daemon is gone; a version that differs from
              what you just installed means an old daemon is still holding the
              port.
            </>,
          ]}
        />
        <Pre>{`ciabatta daemon serve            # run it in the foreground
ciabatta daemon serve --port 9000
ciabatta daemon status | logs    # is it there, and what has it been doing
ciabatta daemon stop             # ask it to exit`}</Pre>
        <P>
          It binds loopback and starts on demand — any ciabatta command probes
          for one and launches it if nothing answers. See{" "}
          <a href="#security">Tokens and access</a> before changing where it
          binds: this API can start processes.
        </P>
      </>
    ),
  },
  {
    id: "remote-cache",
    group: "Reference",
    title: "Remote cache",
    body: (
      <>
        <P>
          A small server anyone can stand up, so a team&apos;s builds stop
          repeating each other&apos;s work. It keeps artifacts on its own
          filesystem in the same layout the local cache uses — no object store
          to provision, no database to migrate.
        </P>
        <Pre>{`# On the server
ciabatta remote-cache init
ciabatta remote-cache start

# On each developer's machine
ciabatta remote-cache login http://cache.example.com:8380
ciabatta cache init --remote http://cache.example.com:8380   # once, for the whole project`}</Pre>
        <P>
          A project is known to the server by its name{" "}
          <em>and an id the server assigns</em>, and that id is written back
          into the workspace config to be committed. It is what makes every
          checkout and every CI runner resolve to the same project: names get
          reused and renamed, and two teams both calling their repo <C>api</C>{" "}
          must never end up silently sharing a cache.
        </P>
        <P>
          Authentication is <C>open</C>, <C>token</C>, or LDAPS against the
          directory you already run, with group membership deciding who gets in
          and who may write. Read access is a convenience;{" "}
          <strong>write access is trust</strong> — whoever can write to a cache
          decides what everyone else&apos;s build produces — which is why
          read-only access exists for both a token user and an LDAP group.{" "}
          <a href="#remote-cache-ldap">LDAP has its own section</a>: the
          settings, both ways of finding a user, and what each error means.
        </P>
        <P>
          The <Link to="/cache">Remote tab</Link> shows the hit rate,{" "}
          <strong>when the cache was last used and last saved to</strong>, what
          is stored against its size limit, the retention policy, and which
          ciabatta builds the server hands out — then this project&apos;s
          targets, worst-missing first, and its recent traffic.
        </P>

        <SubHeading>What it tells you to fix</SubHeading>
        <P>
          The server counts hits, misses and uploads per project and{" "}
          <em>per target</em>, with the last time each happened, and keeps them
          across restarts. From those it derives a short list of things worth
          changing — on the server&apos;s page, the Remote tab, and{" "}
          <C>ciabatta remote-cache status</C>:
        </P>
        <Bullets
          items={[
            <>
              <strong>Uploaded again and again, never reused</strong>: the
              target&apos;s key changes on every build. Open one of its runs in
              cache inspect mode to see what moved.
            </>,
            <>
              <strong>Missed again and again, never uploaded</strong>: nobody
              writes it — every client building it is read-only, or it declares
              no outputs.
            </>,
            <>
              <strong>Hits only a fraction of its lookups</strong>: machines
              build it with different keys — an OS-specific file, an absolute
              path, or a variable that differs between CI and laptops.
            </>,
            <>
              <strong>Still asked for, nothing saved in a week</strong>:
              whatever used to publish to it has stopped.
            </>,
            <>
              <strong>Near its size limit</strong>, and what the last retention
              sweep evicted.
            </>,
          ]}
        />

        <SubHeading>When the cache can&apos;t be reached</SubHeading>
        <P>
          A remote cache that is configured but down is{" "}
          <strong>a warning, not an error</strong>: the run says so once, in
          yellow, and carries on with the local cache. It finds out quickly —
          each server is asked{" "}
          <strong>twice at most, within two seconds</strong> — and the answer
          holds for the rest of the run, so nothing later (a step&apos;s lookup
          or upload, the build report at the end) waits on it again. A server
          that stops answering mid-run is dropped the same way by the first
          request that notices. Questions from <C>ciabatta input</C> come up as
          soon as their step asks them, not after a stalled connection gives up.
        </P>
        <Pre>{`warning: the remote cache at http://cache.example.com:8380 isn't reachable (no answer after 2 tries: …)
warning: building with the local cache only`}</Pre>
        <P>
          The run keeps the connection that first reached each server and sends
          what follows over it, so the server&apos;s name is looked up once, not
          once per request. A flaky DNS resolver that answers some lookups and
          drops others can no longer let the version check through and then fail
          the project&apos;s registration a moment later. If you see the version
          banner followed by a <C>dns error</C>, the name only resolves some of
          the time: pin it in <C>/etc/hosts</C> or fix the resolver.
        </P>

        <SubHeading>Backup servers</SubHeading>
        <P>
          List more servers under <C>cache.remote.backups</C> and a run falls
          over to them when the primary can&apos;t be reached. Each is a URL, or
          a URL with its own <C>tls_verify</C> and <C>read_only</C>. Keeping the
          servers holding the same cache is the servers&apos; job, not the
          client&apos;s: give each one its <C>peers</C> (below).
        </P>
        <Pre>{`cache:
  remote:
    url: https://cache.example.com:8380
    project: 0b6c1f0e-…           # one id, shared by every server
    backups:
      - https://cache-dr.example.com:8380
      - url: https://cache-eu.example.com:8380
        tls_verify: false`}</Pre>
        <P>
          Or give <C>url</C> a list of servers to try, in order. The first is
          the primary and the rest are its backups, tried ahead of any under{" "}
          <C>backups</C> and sharing the remote&apos;s <C>tls_verify</C>. Use{" "}
          <C>backups</C> when one server needs its own settings.
        </P>
        <Pre>{`cache:
  remote:
    url:
      - https://cache.example.com:8380
      - https://cache-dr.example.com:8380
      - https://cache-eu.example.com:8380
    project: 0b6c1f0e-…`}</Pre>
        <Bullets
          items={[
            <>
              <strong>One server at a time.</strong> A run looks up, uploads and
              reports to the first server that answers, and moves to the next
              only when that one goes down. When the primary is down the run
              says <C>using the backup remote cache at …</C>. A miss on the
              server in use is a miss: the others hold the same entries, so
              asking them too would only double every miss.
            </>,
            <>
              <strong>One project id everywhere.</strong> A server that has not
              seen the project yet adopts the id in the config rather than
              minting its own, so the same <C>project:</C> works against all of
              them. Every server needs this version or newer for that.
            </>,
          ]}
        />

        <SubHeading>Servers that keep each other in step</SubHeading>
        <P>
          Each cache server&apos;s own config (<C>remote-cache.yaml</C>) lists
          the other servers under <C>peers</C>. A server pulls from each peer
          what it lacks: <strong>projects</strong>,{" "}
          <strong>cache entries</strong> (artifacts and manifest, checked
          against the manifest&apos;s hashes), <strong>builds</strong> in the
          feed, and <strong>workflow history</strong>. It also carries over a
          later last-use time, so retention ages an entry the same on every
          server. It pulls when it starts, every <C>server.sync_every</C> (a
          minute by default), and straight away when a peer nudges it. A server
          nudges its peers a couple of seconds after it&apos;s written to, so a
          build uploaded to one shows up on the others within seconds.
        </P>
        <Pre>{`# remote-cache.yaml, the same on every server
server:
  sync_every: 1m
peers:
  - https://cache.example.com:8380
  - https://cache-dr.example.com:8380
  - url: https://cache-eu.example.com:8380
    username: peer-sync              # a token user on that server
    password_env: CIABATTA_PEER_TOKEN
    ca_cert: tls/eu-ca.pem`}</Pre>
        <Bullets
          items={[
            <>
              <strong>Copy one list everywhere.</strong> Every server has an
              instance id, and one that finds itself in its <C>peers</C> skips
              that entry. So the same list, with every server on it, works on
              all of them.
            </>,
            <>
              <strong>Pull, never push.</strong> A server only reads from its
              peers, so the user it logs in as (<C>username</C>, with the token
              in the variable <C>password_env</C> names) can be read-only. Leave
              both out for a peer whose <C>auth.mode</C> is <C>open</C>. A
              server that was down catches up by itself once it&apos;s back.
            </>,
            <>
              <strong>Chains converge.</strong> A server that pulled something
              new nudges its own peers, so servers that don&apos;t all list each
              other still end up holding the same cache.
            </>,
            <>
              <strong>Removals stay removed, and stay local.</strong> An entry
              retention evicted, a cleared cache or a forgotten project
              isn&apos;t pulled back from a peer that still has it, for 30 days.
              Removal isn&apos;t copied, though: clear or forget on each server.
            </>,
            <>
              <strong>Watch it.</strong> <C>GET /api/peers</C> says when each
              peer last synced, what came over, and why the last attempt failed
              if it did. The admin page shows the same in its Peers panel, and
              an admin can <strong>Sync now</strong> there (
              <C>POST /api/peers/sync</C>).
            </>,
          ]}
        />
        <P>
          The <Link to="/cache">Remote tab</Link> lists the backups with whether
          each answers right now, and a step&apos;s cache report says when its
          run was served by a backup.
        </P>

        <SubHeading>The server&apos;s own page</SubHeading>
        <P>
          The cache server serves a small admin page at its root — open{" "}
          <C>http://your-cache:8380/</C> in a browser. It shows when the cache
          was last used and saved to, the insights above, every project with its
          targets, recent activity, the largest entries and the ones retention
          will evict next — in light or dark, following the system or chosen in
          its header — and it does the one thing the CLI does badly:{" "}
          <strong>minting credentials</strong>. <C>remote-cache add-user</C>{" "}
          prints a hash for you to paste into the config and restart around; the
          page writes the user to the server&apos;s own list and hands back the
          token there and then. That token is shown exactly once — only its
          SHA-256 is kept — so a lost one is reissued, never recovered.
        </P>
        <P>
          On a <C>token</C> server only an <strong>admin</strong> may do that.
          On an <C>open</C> server anyone who can reach it may, because open
          mode already means &ldquo;I trust whoever is on this network&rdquo;
          and refusing would leave no way to mint the first credential when
          locking the cache down — but a user created on an open server is{" "}
          <strong>never</strong> an admin, or somebody could grant themselves
          lasting control while the door was open and keep it after it was shut.
          On an <C>ldap</C> server nobody is an admin and there is nothing to
          mint — the <a href="#remote-cache-ldap">directory is the user list</a>
          .
        </P>
        <P>
          So the migration from open to authenticated is: create the users you
          want on the page, add one <C>admin: true</C> user to <C>auth.users</C>{" "}
          in the config, set <C>auth.mode: token</C>, and restart.
          Config-declared users stay yours — the page will neither shadow nor
          delete them.
        </P>

        <SubHeading>HTTPS</SubHeading>
        <P>
          The server terminates TLS itself when given a certificate and key, so
          a cache beyond a trusted network needs no reverse proxy in front of
          it:
        </P>
        <Pre>{`# remote-cache.yaml
server:
  port: 8380
  tls:
    cert: tls/cert.pem      # PEM chain, leaf first — relative to this file
    key:  tls/key.pem`}</Pre>
        <P>
          No CA to hand? <C>remote-cache init --tls</C> generates a self-signed
          pair under <C>tls/</C>, valid for <C>localhost</C>, this
          machine&apos;s hostname and any <C>--tls-host</C> you name, and writes
          the section above. The server prints the certificate&apos;s SHA-256
          fingerprint when it starts. Clients then trust that one certificate
          rather than switching verification off:
        </P>
        <Pre>{`ciabatta remote-cache init --tls --tls-host cache.internal
ciabatta remote-cache start              # https://0.0.0.0:8380, with its fingerprint

# On each machine — copy cert.pem over, never key.pem
ciabatta remote-cache login https://cache.internal:8380 --ca-cert cert.pem
# In CI, without a login:
export CIABATTA_REMOTE_CA=/path/to/cert.pem`}</Pre>
        <P>
          Behind a proxy that already terminates TLS, leave <C>server.tls</C>{" "}
          out. If a machine can&apos;t be given the certificate at all, it can
          opt out with <C>cache.remote.tls_verify: false</C> or{" "}
          <C>remote-cache login --no-tls-verify</C>.
        </P>
        <Alert severity="warning" sx={{ mb: 2, maxWidth: "78ch" }}>
          With verification off, HTTPS is an encrypted channel to{" "}
          <em>whoever answered</em> — so the build artifacts it hands back are
          only as trustworthy as the network between you. <C>--ca-cert</C> is
          the better fix wherever it is available.
        </Alert>

        <SubHeading>Running one locally</SubHeading>
        <P>
          Everything above works on one machine, which is the sanest way to try
          the remote cache before pointing a team at it. Two things to know
          first. The cache server and the ciabatta daemon are{" "}
          <strong>different processes</strong> — the daemon serves this web app
          on 80 (or 8099), the cache is its own server on 8380 — so running both
          is just picking two free ports. And <C>remote-cache start</C> runs in
          the foreground: it is a server, and it holds the terminal until you
          stop it.
        </P>
        <Pre>{`# ── Terminal 1: the cache server ──────────────────────────────
mkdir -p ~/scratch/ciabatta-cache && cd ~/scratch/ciabatta-cache
ciabatta remote-cache init --port 8380

# Loopback only: this one is for you, not the network. (\`init\` writes
# 0.0.0.0, which is right for a shared cache and wrong for a local test.)
sed -i 's/bind: 0.0.0.0/bind: 127.0.0.1/' remote-cache.yaml

ciabatta remote-cache start          # holds this terminal`}</Pre>
        <Pre>{`# ── Terminal 2: the daemon and your project ───────────────────
# Move this web app off 8099 if something else is using it.
ciabatta daemon restart --port 9099

cd ~/code/my-project
ciabatta remote-cache login http://127.0.0.1:8380
ciabatta cache init --enable --remote http://127.0.0.1:8380

ciabatta run build                   # first build: uploads

ciabatta cache clean --yes && rm -rf dist   # pretend to be a colleague's machine
ciabatta run build                   # "restored from the remote cache"

ciabatta remote-cache status         # hit rate, storage, retention`}</Pre>
        <P>
          Open <C>http://127.0.0.1:8380/</C> while it is running: that is the
          server&apos;s own admin page, and on an <C>open</C> cache you can mint
          a credential there and use it straight away with{" "}
          <C>ciabatta remote-cache login</C>.
        </P>
        <P>
          Clearing the local store along with the build output is the whole
          trick: it leaves the workspace looking like a fresh checkout, so the
          only place the artifacts can come back from is the server.
        </P>
        <Alert severity="info" sx={{ mb: 2, maxWidth: "78ch" }}>
          <strong>On the daemon&apos;s port.</strong> <C>--port</C> picks the
          port a daemon <em>starts</em> on; it does not move one that is already
          running. A plain <C>ciabatta watch -p 9099</C> with a healthy daemon
          on 80 quietly keeps using 80 — so change it with{" "}
          <C>ciabatta daemon restart --port 9099</C>, or export{" "}
          <C>CIABATTA_DAEMON_PORT=9099</C> before the first command that starts
          one. There is one daemon record (<C>~/.ciabatta/daemon.json</C>), so
          there is one daemon at a time: the port moves rather than a second
          daemon appearing beside the first.
        </Alert>
        <P>
          When you are done, Ctrl-C the server and remove the directory you made
          — everything it stored is under there, and the workspace&apos;s{" "}
          <C>cache.remote</C> section is the only trace left in your project.
        </P>

        <SubHeading>Builds, kept on the server</SubHeading>
        <P>
          Every run in a workspace with a <C>cache.remote</C> reports itself
          when it finishes: the workflow, how it ended, who ran it and where,
          the branch, commit and tag, and <strong>the flow it ran</strong> —
          each step with what it needed, its status and timing, and what the
          cache made of it. Metadata only; logs never leave the machine. The
          server&apos;s page lists them under <strong>Builds</strong> (also at{" "}
          <C>/builds</C>), and opening one draws its flow as a graph. The latest
          500 per project are kept.
        </P>

        <SubHeading>Handing out ciabatta itself</SubHeading>
        <P>
          Point the server at the binaries you want your team on. It hashes
          them, mentions the version in every reply, and tells a client running
          something older. Then <C>ciabatta self update</C> fetches the new
          build from the server it already trusts, checks it against the
          advertised SHA-256, and only then replaces the binary. The hash
          decides, not the version string, so rebuilding without bumping the
          version still updates everybody.
        </P>
        <P>
          Nothing updates automatically. A build tool that swaps its own binary
          out from under a running CI job is a bad build tool; this notices,
          tells you, and waits to be asked.
        </P>

        <SubHeading>One version for everybody</SubHeading>
        <Pre>{`# .ciabatta/ciabatta.yaml, at the repo's root
version: 0.12.4`}</Pre>
        <P>
          Name a version at the top of the root config and any other ciabatta
          refuses to run the repo&apos;s workflows, from the terminal, this app
          or an executor, and says how to install the right one. The match is
          exact. <C>--graph</C> and everything else that only looks still works.
          Leave <C>version</C> out and any ciabatta will do. Versions before
          0.12.4 ignore the setting.
        </P>

        <SubHeading>Uploading a new ciabatta to the cache</SubHeading>
        <P>
          Instead of copying files onto the server, send it the new binary — the
          executable itself, not the release archive:
        </P>
        <Pre>{`ciabatta remote-cache upload ./ciabatta                 # hand it out to linux clients
ciabatta remote-cache upload ./ciabatta --apply         # …and run it on the cache too
ciabatta remote-cache upload ciabatta.exe --platform windows --version 0.7.1`}</Pre>
        <P>
          It takes an admin login <em>and</em> the cache&apos;s <C>update</C>{" "}
          password, and the cache refuses uploads altogether until its config
          sets one:
        </P>
        <Pre>{`update:
  # printf %s 'the password' | sha256sum
  password_sha256: "…"
  # …or the password itself, from the server's environment:
  # password_env: CIABATTA_UPDATE_PASSWORD`}</Pre>
        <Bullets
          items={[
            <>
              <strong>Clients update from it.</strong> An uploaded build
              replaces <C>releases.binaries</C> for its platform, so connected
              clients are told a newer ciabatta is available and{" "}
              <C>ciabatta self update</C> installs it — checked against its
              SHA-256 as always.
            </>,
            <>
              <strong>The version is the binary&apos;s own.</strong> For the
              server&apos;s own platform the cache runs <C>--version</C> on the
              upload, which also refuses a build that won&apos;t start there;
              for another platform, say it with <C>--version</C>.
            </>,
            <>
              <strong>--apply</strong> swaps the server&apos;s own binary —
              keeping the old one as <C>&lt;name&gt;.previous</C> to roll back
              to — and restarts it in place with the same arguments (the same
              process on Linux and macOS, so containers and supervisors see one
              process). The server needs write access to the directory it runs
              from; a container whose binary is baked into its image should be
              updated by rebuilding the image instead.
            </>,
            <>
              The server&apos;s page has the same thing under{" "}
              <strong>ciabatta</strong> on its Cache tab:{" "}
              <strong>Upload a new ciabatta</strong>, greyed out with the reason
              until an <C>update</C> password is configured.
            </>,
          ]}
        />

        <SubHeading>When self update needs sudo</SubHeading>
        <P>
          <C>ciabatta self update</C> replaces the binary where it is installed,
          so it needs write access to that directory. The installers default to
          one you own (<C>~/.local/bin</C>, or{" "}
          <C>%LOCALAPPDATA%\Programs\ciabatta</C> on Windows), so a fresh
          install never hits this. An older one into <C>/usr/local/bin</C> with
          sudo won&apos;t have it, and it says so before downloading anything.
          Three ways through:
        </P>
        <Bullets
          items={[
            <>
              <strong>Move it somewhere you own, once</strong> — the lasting
              fix. Rerun the installer: finding ciabatta somewhere you
              can&apos;t write, it offers to move it into <C>~/.local/bin</C>{" "}
              and removes the old copy (with sudo, that one time). <C>--move</C>{" "}
              says yes without asking. Every later update needs no sudo:
              <Pre>{`curl -fsSL https://forsyth-creations.github.io/Ciabatta/install.sh | sh -s -- --move
export PATH="$HOME/.local/bin:$PATH"     # in ~/.bashrc or ~/.zshrc, if it isn't already`}</Pre>
            </>,
            <>
              <strong>Update with sudo, naming the cache.</strong> Under sudo
              ciabatta runs as root, from root&apos;s home: it can&apos;t see
              your workspace&apos;s <C>cache.remote</C> or your saved login, so
              give it the URL. Downloading a build needs no login.
              <Pre>{`sudo "$(command -v ciabatta)" self update --from https://cache.example.com:8443`}</Pre>
              A cache with a self-signed certificate also needs <C>sudo -E</C>{" "}
              (to keep <C>CIABATTA_REMOTE_CA</C>) or root&apos;s own trust of
              it.
            </>,
            <>
              <strong>On Windows</strong>, install.ps1 puts ciabatta in{" "}
              <C>%LOCALAPPDATA%\Programs\ciabatta</C>, which needs no elevation.
              A copy under <C>Program Files</C> updates from a terminal opened
              with <strong>Run as administrator</strong>, or reinstall with
              install.ps1.
            </>,
          ]}
        />
        <P>
          It also tells you loudly. Every workflow run asks the configured
          remote cache which version it runs, and when that differs from this
          ciabatta the run opens with a warning you can&apos;t miss — a boxed
          banner in the terminal, a filled warning at the top of the run page
          here — naming both versions and what to do about it. A cache that
          isn&apos;t configured, can&apos;t be reached, or takes more than a
          moment to answer skips the check; it never slows down or fails a run.
        </P>
      </>
    ),
  },
  {
    id: "secrets",
    group: "Reference",
    title: "Secrets",
    body: (
      <>
        <P>
          Secrets are the values a workflow needs that no checkout should hold:
          API keys, passwords, deploy tokens. The remote cache keeps them for
          each project, and nothing else does. They come in <em>groups</em>,
          because the same name usually has a different value per target:{" "}
          <C>dev</C> and <C>prod</C> each have their own{" "}
          <C>TF_VAR_root_password</C>. Setting the first secret in a group makes
          the group.
        </P>
        <Pre>{`ciabatta secrets set dev TF_VAR_root_password        # asks for the value, not echoed
pass show padua/root | ciabatta secrets set prod TF_VAR_root_password
ciabatta secrets list                                  # names only, never values
ciabatta secrets rm dev OLD_TOKEN`}</Pre>
        <P>
          They can be set on the cache&apos;s <strong>Secrets</strong> page as
          well. A value can be set or replaced there, never read back.
        </P>

        <SubHeading>Using a group</SubHeading>
        <P>
          <C>ciabatta secrets use GROUP</C> puts a group into the
          terminal&apos;s environment. A program can&apos;t change the shell
          that started it, so it prints the group as <C>export</C> lines for the
          shell to run, and it won&apos;t print them onto a screen:
        </P>
        <Pre>{`eval "$(ciabatta secrets use dev)"                         # bash, zsh
ciabatta secrets use dev --shell fish | source
ciabatta secrets use dev --shell powershell | Out-String | Invoke-Expression`}</Pre>
        <P>
          Every run started from that terminal then finds them as it finds
          anything else exported there. <C>CIABATTA_SECRETS</C> is set to the
          group&apos;s name too, which is how a job offloaded from the terminal
          knows to fetch the same group on its executor (see{" "}
          <strong>Offload a run to another machine</strong>).
        </P>
        <P>
          In GitHub Actions it writes the group to <C>$GITHUB_ENV</C> instead,
          so every later step in the job has it, and registers each value with{" "}
          <C>::add-mask::</C> so the log hides it:
        </P>
        <Pre>{`- run: ciabatta env use dev && ciabatta secrets use dev
- run: ciabatta deploy -e DEPLOY_ENV=dev`}</Pre>

        <SubHeading>Who can read them</SubHeading>
        <P>
          Anyone who may read the cache may list the names. Reading values (
          <C>secrets use</C>) and changing them take write access, which a
          read-only token, the kind a fork&apos;s CI gets, doesn&apos;t have. An
          executor gets a group only for a job that names it, and only while it
          runs that job. On an <C>open</C> cache anyone who can reach it can
          write, so anyone who can reach it can read the secrets: put it in{" "}
          <C>token</C> or <C>ldap</C> mode before you trust it with production
          credentials.
        </P>
        <P>
          The cache stores them in <C>secrets.json</C> in its storage directory,
          readable by its own user only. They aren&apos;t encrypted at rest,
          since the key would have to live on the same disk, so treat that
          directory, and its backups, as you would the secrets themselves.
        </P>
      </>
    ),
  },
  {
    id: "releases",
    group: "Reference",
    title: "Releases",
    body: (
      <>
        <P>
          A cache entry is found by what went <em>into</em> a build and ages out
          when nobody asks for it — right for skipping work, wrong for shipping
          it. A <strong>release</strong> is a labelled cache entry: the same
          verified artifacts, shared through the same remote cache, stored under
          a name and a version instead of its inputs, and{" "}
          <strong>never evicted</strong>.
        </P>
        <Pre>{`# build.yaml — runs in CI on a tag
steps:
  - name: compile
    run: make dist
  - name: publish
    kind: release-push
    needs: [compile]
    release:
      files: ["dist/**"]        # relative to the step's directory

# deploy.yaml
steps:
  - name: fetch
    kind: release-pull          # writes dist/ back where the push found it
  - name: ship
    needs: [fetch]
    run: ./scripts/deploy.sh dist/`}</Pre>
        <Pre>{`ciabatta deploy --release v1.4.2`}</Pre>
        <Bullets
          items={[
            <>
              <strong>The version is explicit.</strong> A push uses{" "}
              <C>release.version</C> (with <C>{"{VAR}"}</C> substitution), else{" "}
              <C>$CIABATTA_RELEASE</C>, else the git tag on HEAD — so a tag
              build publishes under its tag with no configuration. A pull uses{" "}
              <C>release.version</C> or <C>$CIABATTA_RELEASE</C> (what{" "}
              <C>--release</C> sets), and never guesses.
            </>,
            <>
              <strong>A release is immutable.</strong> The same files again is a
              no-op; different files under an existing version are refused
              unless <C>release.overwrite: true</C>.
            </>,
            <>
              <strong>Names default to the step&apos;s sub-workspace</strong>,
              so a package&apos;s build and deploy workflows agree; set{" "}
              <C>release.name</C> to fetch another package&apos;s, and{" "}
              <C>release.into</C> to write somewhere else.
            </>,
            <>
              <C>ciabatta releases list</C>,{" "}
              <C>ciabatta releases push v1.4.2 --file &apos;dist/**&apos;</C>{" "}
              and <C>ciabatta releases pull v1.4.2 --into ./out</C> do the same
              by hand.
            </>,
            <>
              <strong>In the browser</strong>, the remote cache&apos;s{" "}
              <strong>Releases</strong> page groups releases by project, with a
              project picker and a search. Click a release to see its files;
              each has its own download button, and{" "}
              <strong>Download all</strong> takes the whole release as a zip, so
              nobody needs a checkout to fetch one. Each project&apos;s versions are
              paged, newest first. <C>/releases?project=api</C> links straight to a
              project, by name or id.
            </>,
          ]}
        />
      </>
    ),
  },
  {
    id: "offload",
    group: "Reference",
    title: "Offload a run to another machine",
    body: (
      <>
        <P>
          Some builds belong on a bigger machine, or a different one — the
          workstation under the desk, the box with the GPU, the Mac that can
          sign. An <strong>oven executor</strong> is ciabatta running on that
          machine, waiting for work. Add <C>--offload</C> to any workflow and it
          runs there instead of here: at your commit, with your flags, its log
          streaming back to your terminal, and the files it built landing in
          your checkout when it&apos;s done.
        </P>
        <Pre>{`# On the build machine
ciabatta executor start

# Anywhere that uses the same remote cache
ciabatta build --offload
ciabatta build --offload-to gpu-box -e MODE=release
ciabatta build --offload-tag cuda,linux`}</Pre>
        <P>
          It goes through the <a href="#remote-cache">remote cache</a>, which
          has to be set up first: the cache queues the jobs, hands each one to
          an executor, and keeps its log and its outputs until you collect them.
          The executor <em>pulls</em> — it asks the cache for work rather than
          the cache reaching in — so an executor behind a NAT or a firewall
          works as well as one in the next rack. The cache only connects to the
          executor once, to pair with it.
        </P>

        <SubHeading>Start an executor and pair it</SubHeading>
        <P>
          <C>ciabatta executor start</C> checks the network, announces itself on
          it over mDNS (the way a Chromecast does), and prints what a person
          needs to add it:
        </P>
        <Pre>{`ciabatta executor gpu-box
  id            2eb21170-c42e-4bb2-b4f2-b23bf2e662d6
  address       http://192.168.1.20:8381
  pairing code  418-907
  platform      linux-x86_64 · ciabatta 0.10.0
  work dir      ~/.ciabatta/oven/work
  listens on    8381/tcp for pairing · advertises on 5353/udp (mDNS)`}</Pre>
        <P>
          On the cache&apos;s own page, open <strong>Executors</strong>. A cache
          on the same network lists the executor under <em>On this network</em>;
          press <strong>Add</strong> and enter the code. From anywhere else, use{" "}
          <em>Add manually</em> with the address and the code. Pairing takes a
          cache admin. The executor remembers the pairing across restarts, so
          this happens once.
        </P>
        <P>
          Each executor on the page says whether it is active. <em>Ready</em>{" "}
          means it is checking in and waiting for work; <em>Running job N</em>{" "}
          links to that job&apos;s log; <em>Offline</em> means it hasn&apos;t
          been heard from for a minute — it was stopped, or the machine is
          asleep. Click an executor for when it was online over the last day,
          week or month. An executor found on the network is either{" "}
          <em>available</em> or <em>paired with another cache</em>; pairing that
          one here moves it, and the other cache stops reaching it.
        </P>
        <FieldTable
          rows={[
            [
              "--name NAME",
              "What the cache calls it, and what --offload-to names. Defaults to the host name. Two executors on one cache can't share a name.",
            ],
            [
              "--port PORT",
              "The port it listens on for pairing. Defaults to 8381, the cache's port plus one.",
            ],
            [
              "--allow-repo URL",
              "Only build repositories whose URL matches. Repeatable, globs allowed: --allow-repo 'git@github.com:my-org/*'. Without it, any repository a cache user offloads is built.",
            ],
            [
              "--dir DIR",
              "Keep its identity, pairing and checkouts here instead of ~/.ciabatta/oven. A second executor on the same machine needs its own.",
            ],
            [
              "--work-dir DIR",
              "Where repositories and job checkouts go, if not <dir>/work. Put it on the big disk.",
            ],
            [
              "--no-mdns",
              "Don't announce it on the network. Add it by address instead.",
            ],
            [
              "--unpair",
              "Forget the cache it was paired with, and wait to be paired again.",
            ],
            ["--insecure", "Don't verify the cache's TLS certificate."],
            [
              "--no-login-env",
              "Run jobs with the executor's own environment instead of its user's login shell's (see below).",
            ],
            [
              "--fresh-checkouts",
              "Clone every job afresh and delete it when it ends, rather than keeping a warm checkout per repository (see Warm checkouts below). Slower, but no job ever sees what another left behind.",
            ],
          ]}
        />

        <SubHeading>Jobs get the user&apos;s login environment</SubHeading>
        <P>
          An executor started by systemd, launchd, cron or <C>nohup</C> never
          reads <C>~/.profile</C> or <C>~/.bashrc</C>, so tools a person
          installs for themselves (rustup&apos;s <C>~/.cargo/bin</C>, nvm,
          pyenv, Homebrew) would be missing from its jobs:{" "}
          <C>cargo: not found</C> on a machine where <C>cargo</C> works in a
          terminal. So before each job the executor starts its user&apos;s shell
          as a login, interactive shell (<C>$SHELL -l -i</C>), reads its
          environment, and runs the job&apos;s git and workflow with it. The
          job&apos;s log opens with the shell it asked:
        </P>
        <Pre>{`▶ environment from /bin/bash (login shell)`}</Pre>
        <P>
          It&apos;s asked again for every job, so a tool installed since is
          found without restarting the executor. A shell that fails or takes
          more than ten seconds leaves the job with the executor&apos;s own
          environment, and the log says so. The environment is the user the
          executor <em>runs as</em>: SSH keys, <C>known_hosts</C> and toolchains
          all come from that user&apos;s home, which may not be the account you
          log in with. <C>--no-login-env</C> turns it off.
        </P>

        <SubHeading>The ports it needs</SubHeading>
        <P>
          Before it announces itself, the executor checks for a firewall that
          would hide it — ufw, firewalld, the macOS application firewall,
          Windows Firewall — and for a network where multicast doesn&apos;t
          work, and says what to open:
        </P>
        <Bullets
          items={[
            <>
              <strong>8381/tcp, inbound</strong> — so the cache can pair with
              it. Only needed while pairing.
            </>,
            <>
              <strong>5353/udp</strong> — mDNS, so a cache on the same network
              finds it, on both machines. Without it everything still works; you
              add the executor by address.
            </>,
            <>
              <strong>The cache&apos;s port, outbound</strong> — the executor
              asks the cache for work, so this is the connection that matters
              day to day.
            </>,
          ]}
        />
        <Pre>{`sudo ufw allow 8381/tcp && sudo ufw allow 5353/udp`}</Pre>

        <SubHeading>Offload a run</SubHeading>
        <P>
          <C>--offload</C> goes on any workflow run, with the same flags it
          would have locally — <C>--only</C>, <C>--solo</C>, <C>--filter</C>,{" "}
          <C>-e</C>, <C>--force</C> and the arguments after <C>...</C> all go
          with it. <C>--offload-to NAME</C> picks the executor; without it the
          first free one takes the job. Executors run one job at a time, so when
          they are all busy, the job waits in the queue.
        </P>
        <P>
          To pick an executor by what it can do rather than by name, tag it:
          open it on the cache&apos;s <strong>Executors</strong> page and add
          tags — <C>gpu</C>, <C>macos-signing</C>, <C>arch=arm64</C>, whatever
          your workflows need (adding them takes a cache admin). Then{" "}
          <C>--offload-tag gpu</C> sends the job to the first free executor with
          that tag. Give several, repeated or comma-separated, and it needs all
          of them; with <C>--offload-to</C> as well, that executor has to have
          them. Tags are lower-case words without spaces. A job no paired
          executor could take is refused at once, with the tags each executor
          has, rather than left in the queue; one whose executors are only
          offline waits for them.
        </P>
        <Pre>{`$ ciabatta build --offload -e MODE=release
Offloaded as job 12 — build at 3f9c2a1e04b7 on the first free executor
  Ctrl-C stops watching, not the job · \`ciabatta offload cancel 12\` stops it
…the run's log, as it happens…
✓ job 12 succeeded
3 output files → offloaded/12/`}</Pre>
        <P>
          The executor builds a <em>commit</em>, not your working tree, so it
          has to be able to fetch it. ciabatta refuses to offload when tracked
          files have uncommitted changes, or when the commit isn&apos;t on any
          remote branch yet, and says which: commit, or <C>git push</C>. It
          sends the URL of the remote your branch tracks, and the executor
          clones that with its own git credentials — so give the build machine
          an SSH key or a credential helper that can read the repository. It
          never prompts.
        </P>
        <P>
          The run checks the commit out on its branch, so <C>CIABATTA_BRANCH</C>
          , <C>CIABATTA_COMMIT</C> and <C>CIABATTA_PATH</C> are what they would
          have been on your machine. The environment goes with it too, as far as
          the commit can&apos;t bring it: the run uses the same env profile (
          <C>--env-profile</C>, or the one <C>ciabatta env use</C> elected), and
          every variable it depends on whose value comes from your terminal or
          from a file git doesn&apos;t have, such as your local <C>.env</C>, is
          carried over. Variables that describe your machine (<C>PATH</C>,{" "}
          <C>HOME</C>, …) stay behind, and so do the files the commit has, which
          the executor reads from its own checkout. The cache keeps the carried
          values beside the job, hands them to nobody but the executor running
          it, and deletes them when the job ends. A job&apos;s page shows only
          their names.
        </P>
        <P>
          With a secrets group in use (<C>ciabatta secrets use dev</C>, see{" "}
          <strong>Secrets</strong>), the job names the group and the executor
          fetches its values from the cache itself. They never travel in the
          job, and every line of its log has their values masked before it
          reaches the cache.
        </P>
        <Pre>{`$ eval "$(ciabatta secrets use dev)"
$ ciabatta deploy --offload-to galileo -e DEPLOY_ENV=dev
Offloaded as job 31 — deploy at 9b1e0c47aa21 on galileo
  carrying env profile dev · secrets group dev · 1 variable(s) from here: PADUA_VERSION`}</Pre>

        <SubHeading>What comes back</SubHeading>
        <P>
          When the job ends, every file its steps declare as cache{" "}
          <C>outputs</C> (and, for a Cargo step, the binaries Cargo names) is
          sent back and lands under <C>offloaded/</C>, in a folder named after
          the job&apos;s number — so two variants of the same commit built with
          different flags land side by side, not on top of each other:
        </P>
        <Pre>{`offloaded/
  12/out/app            # ciabatta build --offload
  13/out/app            # ciabatta build --offload -e MODE=debug`}</Pre>
        <P>
          Outputs travel 16 at a time, and the job&apos;s log says how far they
          have got. An upload that fails or stalls is tried again, and
          cancelling works at this point too: the job ends as cancelled, and its
          message says how the run itself went.
        </P>
        <P>
          A step without declared outputs still runs; nothing of it comes back.
          The run sees its number as <C>CIABATTA_EXECUTION_NUMBER</C>, for a
          step that wants to name what it builds after it too. Move the folder
          with <C>offload_dir</C> in the workspace root&apos;s config — and add
          it to <C>.gitignore</C>:
        </P>
        <Pre>{`# .ciabatta/ciabatta.yaml, at the workspace root
workspace:
  offload_dir: build/offloaded`}</Pre>

        <SubHeading>Look after a job</SubHeading>
        <P>
          Ctrl-C stops <em>watching</em>; the job carries on, and you can come
          back to it. Cancelling stops it on the executor within a few seconds —
          everything the run started, including anything it left running in the
          background. The cache&apos;s Executors page lists the same jobs, with
          each one&apos;s live log and a Cancel button. A job&apos;s page also
          draws the flowchart of its run (the same graph the Builds page shows),
          and it moves as the run does: an offloaded run sends its build record
          as each step starts and finishes, at most once a second, and the
          finished record replaces it at the end. When a step runs{" "}
          <C>ciabatta build</C> or the like itself, that run&apos;s own
          flowchart is behind a button below the job&apos;s. A run still going isn&apos;t
          listed on the Builds page until it ends. The Executors list shows the
          ciabatta each executor runs, which it reports with every poll for
          work, so it is right again within a minute of an upgrade.
        </P>
        <Pre>{`ciabatta offload list            # this project's recent jobs (--all for every project's)
ciabatta offload logs 12         # follow its log, and fetch its outputs when it ends
ciabatta offload fetch 12        # download a finished job's outputs again
ciabatta offload cancel 12       # stop it`}</Pre>
        <P>
          And the executors themselves, from any machine that uses the cache:
        </P>
        <Pre>{`ciabatta executor list           # what there is to run on, and what each is doing
ciabatta executor status gpu-box # its job, and when it was last online
ciabatta executor stop gpu-box   # cancel the job it's running
ciabatta executor remove gpu-box # unpair it from the cache`}</Pre>
        <P>
          After every job, however it ended, the executor cleans up: it stops
          anything still running and tidies its copy of the repository.
          Repositories nobody has offloaded for 30 days are deleted, with their
          warm checkouts. The cache keeps the last 200 jobs, with their logs and
          outputs; a job whose executor goes silent for five minutes is marked
          failed.
        </P>

        <SubHeading>Warm checkouts</SubHeading>
        <P>
          An executor keeps one checkout per repository between jobs, in{" "}
          <C>&lt;work dir&gt;/checkouts/</C>, so a build picks up where the last
          one stopped instead of starting cold. Before each job it brings that
          checkout to the job&apos;s commit as a fresh clone would have it:
          tracked files are reset and untracked files are removed. Files git{" "}
          <em>ignores</em> are kept, which means <C>target/</C>,{" "}
          <C>node_modules/</C>, and the like. Because the checkout stays at one
          path, ciabatta&apos;s local step cache on the executor is the same
          from job to job too, so a step whose inputs haven&apos;t changed is a
          cache hit there. Nothing a step declares as an output is deleted
          before a run, so a lockfile listed under <C>outputs</C> is still
          there for <C>yarn install --immutable</C>. When a job fails, what it
          sends back is limited to its own outputs: tracked files, and files
          written during the job. An earlier job&apos;s build that a failed
          step never got to replace stays on the executor. The log says which
          kind of checkout a job got:
        </P>
        <Pre>{`▶ reusing the warm checkout at 3f2a9c1d04be on main (git-ignored files kept)`}</Pre>
        <P>
          Leftovers can also be why a build fails. So when two jobs in a row
          fail in a repository&apos;s checkout, the next one deletes it and its
          local step cache and starts from a fresh clone. If that one fails
          too, the code is at fault rather than the leftovers, so it isn&apos;t
          wiped again until a job there succeeds. A cancelled job doesn&apos;t
          count either way. A checkout that can&apos;t be reset (a corrupt{" "}
          <C>.git</C>, say) is cloned again on the spot. To get the old
          behaviour, a new clone for every job deleted when it ends, start the
          executor with <C>--fresh-checkouts</C>.
        </P>

        <Alert severity="warning" sx={{ my: 2, maxWidth: "78ch" }}>
          An executor runs whatever workflow it is sent, as the user it runs as.
          Anyone who can write to the cache can send it one — read-only users
          can&apos;t — so on a cache in <C>open</C> mode that is anyone who can
          reach it. Run executors under an account of their own, and use{" "}
          <C>--allow-repo</C> to limit what they will build. Pairing hands the
          executor its credential over plain HTTP, so pair on a network you
          trust.
        </Alert>
      </>
    ),
  },
  {
    id: "remote-cache-ldap",
    group: "Reference",
    title: "LDAP for the remote cache",
    body: (
      <>
        <P>
          <C>auth.mode: ldap</C> hands the question of who somebody is back to
          the directory you already run, so a cache needs no user list of its
          own: people leave the company in one place, and the cache finds out.
          This is the whole of <C>auth.ldap</C> in the server&apos;s{" "}
          <C>remote-cache.yaml</C> — see{" "}
          <a href="#remote-cache">Remote cache</a> for the server itself.
        </P>
        <P>
          It is two steps, and keeping them apart is what makes the settings
          below make sense. <strong>Authentication</strong> is a bind: ciabatta
          connects as the user with the password they typed, and if the
          directory accepts it, the password was right. Nothing is verified
          locally and no credential is stored — ciabatta holds the password only
          for as long as it takes to pass it on. <strong>Authorization</strong>{" "}
          is a second look, after the bind: their group memberships decide
          whether they are allowed in at all, and whether they may write.
        </P>

        <SubHeading>Step one: turning a username into a DN</SubHeading>
        <P>
          A bind needs a full DN, and people type usernames. There are two ways
          across that gap and you must configure exactly one of them — the
          server refuses to start with neither.
        </P>
        <P>
          <strong>A template</strong>, when everyone lives under one branch.
          Cheapest: no search, no service account, one round trip.
        </P>
        <Pre>{`auth:
  mode: ldap
  ldap:
    url: ldaps://ldap.example.com:636
    bind_dn: "uid={username},ou=people,dc=example,dc=com"`}</Pre>
        <P>
          It stops working the moment somebody is in a different OU, which is
          the usual reason to want the other one. <C>bind_dn</C> must contain{" "}
          <C>{"{username}"}</C> — it is a template, and a DN without it would
          log everybody in as the same person, so the server refuses it at
          startup rather than at first login.
        </P>
        <P>
          <strong>A search</strong>, when they are not all in one place. Look
          the user up first, then bind as whatever DN comes back.
        </P>
        <Pre>{`auth:
  mode: ldap
  ldap:
    url: ldaps://ldap.example.com:636
    base_dn: "dc=example,dc=com"
    user_filter: "(uid={username})"          # AD: (sAMAccountName={username})
    # Only if the directory refuses anonymous search:
    search_dn: "cn=ciabatta,ou=services,dc=example,dc=com"
    search_password_env: CIABATTA_LDAP_PASSWORD`}</Pre>
        <P>
          The service account is optional — without <C>search_dn</C> the search
          is anonymous, which plenty of directories allow. If you do set it,{" "}
          <C>search_password_env</C> is required, and it names an{" "}
          <em>environment variable</em> rather than holding the password: a
          password in an environment variable is not wonderful, but a password
          in a config file that ends up in git is worse. The variable has to be
          set in the environment <C>remote-cache start</C> runs in, so it
          belongs in the service unit or the container definition, not in a
          shell you later close.
        </P>
        <Alert severity="info" sx={{ mb: 2, maxWidth: "78ch" }}>
          Usernames are escaped (RFC 4515) before they are substituted into
          either the template or the filter, so a name containing <C>)</C> or{" "}
          <C>*</C> cannot rewrite the query it lands in. You do not need to
          sanitise anything yourself.
        </Alert>

        <SubHeading>Step two: who gets in, and who may write</SubHeading>
        <P>
          After the bind, ciabatta reads the user&apos;s own entry for{" "}
          <C>group_attribute</C> — <C>memberOf</C> unless you say otherwise —
          and compares it against two lists. Comparisons ignore case, and the
          values are whatever your directory puts in that attribute, which is
          normally a full group DN rather than a bare name.
        </P>
        <Bullets
          items={[
            <>
              <C>required_group</C> — anyone not in it is refused, even though
              their password was correct.{" "}
              <strong>
                Without it, every account in the directory can read the cache
              </strong>
              , which is a larger set of people than it sounds.
            </>,
            <>
              <C>write_groups</C> — members may write; everyone else who got in
              is read-only. An empty list (the default) means everyone who
              authenticates may write.
            </>,
          ]}
        />
        <P>
          Read access is a convenience. <strong>Write access is trust</strong>:
          whoever can write to a cache decides what everyone else&apos;s build
          produces, because that is precisely what a cache hand-back is. A
          reasonable shape is engineers read, CI writes.
        </P>
        <Pre>{`    required_group: "cn=engineering,ou=groups,dc=example,dc=com"
    group_attribute: memberOf
    write_groups:
      - "cn=ci,ou=groups,dc=example,dc=com"`}</Pre>
        <Alert severity="warning" sx={{ mb: 2, maxWidth: "78ch" }}>
          <strong>Nobody is an admin on an LDAP cache.</strong> The directory is
          the user list, so there is nothing to mint and no user-management API
          to reach: LDAP never grants <C>admin</C>, and <C>auth.users</C> is not
          consulted in this mode at all. Membership changes belong in the
          directory. (The 403 you get from <C>/api/users</C> suggests adding{" "}
          <C>admin: true</C> under <C>auth.users</C>; that advice is for a{" "}
          <C>token</C> server and will not work here.)
        </Alert>

        <SubHeading>TLS</SubHeading>
        <P>
          <C>tls_verify</C> defaults to on and should stay on. It matters more
          here than anywhere else in ciabatta: LDAPS with verification off is an
          encrypted channel to <em>whoever answered the connection</em>, and for
          a protocol whose entire job is to say who somebody is, that is worse
          than useless — it means handing every password typed into{" "}
          <C>remote-cache login</C> to whatever the network pointed you at. Turn
          it off only against a directory you are running yourself to try this
          out.
        </P>

        <SubHeading>Every setting</SubHeading>
        <LdapSettingsTable />

        <SubHeading>What a developer does</SubHeading>
        <P>
          Nothing LDAP-specific. The client asks the server what it wants and
          prompts accordingly — for a password rather than a token, in this
          mode.
        </P>
        <Pre>{`ciabatta remote-cache login https://cache.example.com
# Username for https://cache.example.com: ada
# Password for https://cache.example.com:`}</Pre>
        <P>
          What comes back is a session, not the password: the server issues a
          bearer token, keeps only its SHA-256, and the client stores it in{" "}
          <C>~/.ciabatta/remote-cache.json</C> keyed by server URL. The
          directory is contacted once, at login — every build after that is the
          session token, so a slow directory costs one login rather than one
          round trip per step. Sessions last <C>auth.session_ttl</C> (30 days by
          default, and it is not LDAP-specific); after that, <C>login</C> again.
          Revoking someone in the directory stops them logging in again, but
          does not expire a session they already hold — shorten{" "}
          <C>session_ttl</C> if that gap matters to you.
        </P>
        <P>
          Non-interactive callers pass <C>--username</C> and{" "}
          <C>--password-env</C>, which is the shape CI wants:
        </P>
        <Pre>{`ciabatta remote-cache login https://cache.example.com \\
  --username ci --password-env CIABATTA_CACHE_PASSWORD`}</Pre>

        <SubHeading>Trying it before you point a team at it</SubHeading>
        <P>
          A throwaway directory is the fastest way to find out whether your
          filter is right. This one comes with a handful of users, all with the
          password <C>ada</C>:
        </P>
        <Pre>{`docker run --rm -p 1389:1389 \\
  -e LDAP_USERS=ada,grace -e LDAP_PASSWORDS=ada,grace \\
  -e LDAP_ROOT=dc=example,dc=org \\
  bitnami/openldap:latest`}</Pre>
        <Pre>{`# remote-cache.yaml — a test directory, so plaintext and no verification
auth:
  mode: ldap
  ldap:
    url: ldap://127.0.0.1:1389
    bind_dn: "cn={username},ou=users,dc=example,dc=org"
    tls_verify: false`}</Pre>
        <P>
          Then <C>ciabatta remote-cache start</C> in one terminal and{" "}
          <C>ciabatta remote-cache login http://127.0.0.1:8380</C> in another. A
          wrong filter shows up immediately as{" "}
          <C>Invalid username or password</C>; a wrong <C>required_group</C>{" "}
          shows up as the more specific message below, which is how you tell the
          two apart.
        </P>

        <SubHeading>When it doesn&apos;t work</SubHeading>
        <P>
          Settings are validated at <em>startup</em>, deliberately: a cache
          configured for LDAP with no <C>ldap:</C> block refuses to start rather
          than serving happily for a week and then failing the first person who
          tries to log in. So most mistakes are a server that will not come up,
          with the reason on stderr.
        </P>
        <Table size="small" sx={{ minWidth: 620, mb: 2 }}>
          <TableHead>
            <TableRow>
              <TableCell sx={{ width: "45%" }}>What you see</TableCell>
              <TableCell>What it means</TableCell>
            </TableRow>
          </TableHead>
          <TableBody>
            <TableRow hover>
              <TableCell
                sx={{
                  fontFamily: monoFontStack,
                  fontSize: 13,
                  verticalAlign: "top",
                }}
              >
                auth.mode is &apos;ldap&apos; but there is no auth.ldap section
              </TableCell>
              <TableCell>
                <Typography variant="body2" color="text.secondary">
                  The mode is set but the block is missing or commented out.
                </Typography>
              </TableCell>
            </TableRow>
            <TableRow hover>
              <TableCell
                sx={{
                  fontFamily: monoFontStack,
                  fontSize: 13,
                  verticalAlign: "top",
                }}
              >
                auth.ldap needs either bind_dn or base_dn
              </TableCell>
              <TableCell>
                <Typography variant="body2" color="text.secondary">
                  Neither route to a DN is configured. Pick one of the two
                  above.
                </Typography>
              </TableCell>
            </TableRow>
            <TableRow hover>
              <TableCell
                sx={{
                  fontFamily: monoFontStack,
                  fontSize: 13,
                  verticalAlign: "top",
                }}
              >
                auth.ldap.bind_dn must contain {"{username}"}
              </TableCell>
              <TableCell>
                <Typography variant="body2" color="text.secondary">
                  A literal DN was given where a template belongs — it would
                  authenticate everyone as one person.
                </Typography>
              </TableCell>
            </TableRow>
            <TableRow hover>
              <TableCell
                sx={{
                  fontFamily: monoFontStack,
                  fontSize: 13,
                  verticalAlign: "top",
                }}
              >
                search_dn is set but search_password_env isn&apos;t
              </TableCell>
              <TableCell>
                <Typography variant="body2" color="text.secondary">
                  A service account with no way to authenticate it.
                </Typography>
              </TableCell>
            </TableRow>
            <TableRow hover>
              <TableCell
                sx={{
                  fontFamily: monoFontStack,
                  fontSize: 13,
                  verticalAlign: "top",
                }}
              >
                …names CIABATTA_LDAP_PASSWORD, but it isn&apos;t set
              </TableCell>
              <TableCell>
                <Typography variant="body2" color="text.secondary">
                  The variable is missing from the environment the{" "}
                  <em>server</em> runs in. Usually a service unit that never got
                  it.
                </Typography>
              </TableCell>
            </TableRow>
            <TableRow hover>
              <TableCell
                sx={{
                  fontFamily: monoFontStack,
                  fontSize: 13,
                  verticalAlign: "top",
                }}
              >
                The LDAP service account could not bind
              </TableCell>
              <TableCell>
                <Typography variant="body2" color="text.secondary">
                  <C>search_dn</C> or its password is wrong. This is the search
                  account, not the person logging in.
                </Typography>
              </TableCell>
            </TableRow>
            <TableRow hover>
              <TableCell
                sx={{
                  fontFamily: monoFontStack,
                  fontSize: 13,
                  verticalAlign: "top",
                }}
              >
                Invalid username or password
              </TableCell>
              <TableCell>
                <Typography variant="body2" color="text.secondary">
                  Deliberately ambiguous — it is the same whether the account
                  doesn&apos;t exist, the filter didn&apos;t match it, or the
                  password was wrong, so the endpoint can&apos;t be used to
                  enumerate accounts. Check <C>user_filter</C> against the
                  directory before assuming a typo.
                </Typography>
              </TableCell>
            </TableRow>
            <TableRow hover>
              <TableCell
                sx={{
                  fontFamily: monoFontStack,
                  fontSize: 13,
                  verticalAlign: "top",
                }}
              >
                ada authenticated, but is not a member of cn=engineering,…
              </TableCell>
              <TableCell>
                <Typography variant="body2" color="text.secondary">
                  The password was right and <C>required_group</C> refused them.
                  If it is wrong, compare against what <C>group_attribute</C>{" "}
                  actually contains — usually full DNs, not bare names.
                </Typography>
              </TableCell>
            </TableRow>
            <TableRow hover>
              <TableCell
                sx={{
                  fontFamily: monoFontStack,
                  fontSize: 13,
                  verticalAlign: "top",
                }}
              >
                ada has read-only access to this cache
              </TableCell>
              <TableCell>
                <Typography variant="body2" color="text.secondary">
                  They got in, but are in none of <C>write_groups</C>. Builds
                  still read from the cache; only the upload is refused.
                </Typography>
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
        <P>
          An empty password is rejected before the directory is contacted at
          all: most directories treat a bind with no password as an anonymous
          bind and <em>succeed</em>, which would let anyone in as anyone.
        </P>
      </>
    ),
  },
  {
    id: "api",
    group: "Reference",
    title: "The HTTP API",
    body: (
      <>
        <P>
          Everything this app does, it does through the routes below — there is
          no private channel. Anything here is equally available to <C>curl</C>,
          a script, or an editor plugin.
        </P>
        <P>
          Project-scoped routes take the project id as{" "}
          <C>?project=&lt;id&gt;</C> (or a <C>project</C> field in the body).
          Errors come back as <C>{'{ "error": "…" }'}</C> with a meaningful
          status; some carry structured fields as well, like the{" "}
          <C>missing_env</C> list on a rejected run.
        </P>
        <Pre>{`TOKEN=$(jq -r .token ~/.ciabatta/daemon.json)
PORT=$(jq -r .port  ~/.ciabatta/daemon.json)

curl -s "http://127.0.0.1:$PORT/api/health"

curl -s -H "Authorization: Bearer $TOKEN" \\
  "http://127.0.0.1:$PORT/api/projects"

curl -N -H "Authorization: Bearer $TOKEN" \\
  "http://127.0.0.1:$PORT/api/watch/sessions/1/stream"`}</Pre>
        <EndpointTable />
      </>
    ),
  },
  {
    id: "security",
    group: "Reference",
    title: "Tokens and access",
    body: (
      <>
        <P>
          The daemon generates a token at startup and records it in{" "}
          <C>~/.ciabatta/daemon.json</C> alongside its port and pid. Every route
          except <C>/api/health</C> requires it as{" "}
          <C>Authorization: Bearer &lt;token&gt;</C>.
        </P>
        <P>
          There is no login flow because there is nothing to log into: the
          daemon injects the token into the page it serves as a{" "}
          <C>&lt;meta name=&quot;ciabatta-token&quot;&gt;</C> tag. Anyone who
          can load the page can already read the token file, so this costs a
          local user nothing — and it keeps mutating routes closed when the
          daemon is bound somewhere other than loopback. <C>EventSource</C>{" "}
          can&apos;t set headers, so streams accept <C>?token=</C> instead.
        </P>
        <Alert severity="warning" sx={{ my: 2, maxWidth: "78ch" }}>
          This API starts processes. Bound to anything but loopback, anyone who
          can reach the port and read the token can run commands as you. The
          daemon logs a warning when you do it; treat that as the whole security
          model.
        </Alert>
      </>
    ),
  },
];

export function DocsPage() {
  const { data: health } = useHealth();
  const theme = useTheme();
  // One search box, wherever there's room for it: at the top of the contents
  // rail on a wide screen, above the sections where the rail is hidden.
  const wide = useMediaQuery(theme.breakpoints.up("lg"));
  const sections = useRef<HTMLDivElement>(null);
  const search = <DocsSearch root={sections} offset={ANCHOR_OFFSET} />;

  return (
    <Box>
      <PageHeader
        title="Docs"
        description="Ciabatta cares about everything that goes into a step — the files it reads, the variables it reads, and what had to happen first. This is how to tell it: set a project up, declare those inputs, and run the thing. Shipped in the same binary as the app, so it always matches what you're running."
      />

      <GlobalStyles
        styles={{
          "::highlight(ciabatta-docs-search)": {
            backgroundColor:
              theme.palette.mode === "dark"
                ? "rgba(255, 200, 0, 0.35)"
                : "rgba(255, 200, 0, 0.45)",
            color: "inherit",
          },
          "::highlight(ciabatta-docs-search-current)": {
            backgroundColor: theme.palette.warning.main,
            color: theme.palette.getContrastText(theme.palette.warning.main),
          },
        }}
      />

      {!wide && <Box sx={{ mb: 3 }}>{search}</Box>}

      <Grid container spacing={4}>
        <Grid size={{ xs: 12, lg: 9 }} ref={sections}>
          {SECTIONS.map((section, index) => (
            <Box
              key={section.id}
              id={section.id}
              component="section"
              sx={{ scrollMarginTop: `${ANCHOR_OFFSET}px` }}
            >
              {index > 0 && <Divider sx={{ my: 4 }} />}
              {/* The one place the page changes character — from a walkthrough
                  to the manual behind it — says so out loud. */}
              {section.group !== SECTIONS[index - 1]?.group && (
                <Typography variant="overline" color="text.secondary">
                  {section.group}
                </Typography>
              )}
              <Typography variant="h2" sx={{ mb: 1.5 }}>
                {section.title}
              </Typography>
              {section.body}
            </Box>
          ))}

          <Divider sx={{ my: 4 }} />
          <Typography variant="caption" color="text.secondary">
            {health
              ? `These docs ship with ciabatta ${health.version} — the daemon answering this page.`
              : "These docs ship with the binary serving this page."}
          </Typography>
        </Grid>

        {/* On narrower screens the nav rail already competes for width, and the
            sections are short enough to scroll. */}
        <Grid size={{ lg: 3 }} sx={{ display: { xs: "none", lg: "block" } }}>
          <Box
            sx={{
              position: "sticky",
              top: ANCHOR_OFFSET,
              // Results can outgrow the window; the rail scrolls on its own.
              maxHeight: `calc(100vh - ${ANCHOR_OFFSET + 16}px)`,
              overflowY: "auto",
            }}
          >
            {wide && <Box sx={{ mb: 2 }}>{search}</Box>}
            <List dense disablePadding>
              {SECTIONS.map((section, index) => (
                <Fragment key={section.id}>
                  {section.group !== SECTIONS[index - 1]?.group && (
                    <Typography
                      variant="overline"
                      color="text.secondary"
                      sx={{ display: "block", mt: index === 0 ? 0 : 1.5 }}
                    >
                      {section.group}
                    </Typography>
                  )}
                  <ListItemButton
                    component="a"
                    href={`#${section.id}`}
                    sx={{ borderRadius: 1, py: 0.25 }}
                  >
                    <ListItemText
                      primary={section.title}
                      primaryTypographyProps={{ variant: "body2" }}
                    />
                  </ListItemButton>
                </Fragment>
              ))}
            </List>
          </Box>
        </Grid>
      </Grid>
    </Box>
  );
}

import { Fragment, useEffect, useState } from "react";
import {
  Alert,
  Box,
  Button,
  Card,
  CircularProgress,
  Collapse,
  IconButton,
  LinearProgress,
  MenuItem,
  Table,
  TableBody,
  TableCell,
  TableContainer,
  TableHead,
  TablePagination,
  TableRow,
  TextField,
  Typography,
} from "@mui/material";
import DownloadIcon from "@mui/icons-material/Download";
import ExpandMoreIcon from "@mui/icons-material/ExpandMore";

import {
  api,
  downloadArtifact,
  downloadRelease,
  type Artifact,
  type ProjectRelease,
} from "../api";
import { EmptyRow, Mono, NoData, Section, When } from "../components/ui";
import { human } from "../format";
import { useLoad } from "../useLoad";

/** How many of a project's releases a page holds, to begin with. */
const PAGE_SIZES = [10, 25, 50, 100];

interface Group {
  id: string;
  name: string;
  /** Told apart by id when another project has the same name. */
  ambiguous: boolean;
  releases: ProjectRelease[];
}

/** By project, in the order the newest release puts them. */
function byProject(releases: ProjectRelease[]): Group[] {
  const groups = new Map<string, Group>();
  for (const r of releases) {
    const group = groups.get(r.project) ?? {
      id: r.project,
      name: r.project_name || r.project,
      ambiguous: false,
      releases: [],
    };
    group.releases.push(r);
    groups.set(r.project, group);
  }
  const all = [...groups.values()];
  const names = new Map<string, number>();
  for (const g of all) names.set(g.name, (names.get(g.name) ?? 0) + 1);
  return all.map((g) => ({ ...g, ambiguous: names.get(g.name)! > 1 }));
}

/** A project's name, with the start of its id when the name isn't enough. */
function ProjectName({ group }: { group: Group }) {
  return (
    <>
      {group.name}
      {group.ambiguous && (
        <Box
          component="span"
          sx={{ color: "text.secondary", ml: 1, textTransform: "none" }}
        >
          <Mono title={group.id}>{group.id.slice(0, 8)}</Mono>
        </Box>
      )}
    </>
  );
}

const count = (n: number, noun: string) => `${n} ${noun}${n === 1 ? "" : "s"}`;

export function Releases({ refreshKey }: { refreshKey: number }) {
  const { data, error, loading } = useLoad(
    () => api<{ releases: ProjectRelease[] }>("/api/releases"),
    refreshKey,
  );
  // The picked project lives in the address, so a project's page can be linked.
  const [project, setProject] = useState(
    () => new URLSearchParams(location.search).get("project") ?? "",
  );
  const [search, setSearch] = useState("");

  useEffect(() => {
    const onPop = () =>
      setProject(new URLSearchParams(location.search).get("project") ?? "");
    window.addEventListener("popstate", onPop);
    return () => window.removeEventListener("popstate", onPop);
  }, []);

  if (error)
    return (
      <Alert severity="error" sx={{ mt: 3 }}>
        {error}
      </Alert>
    );
  if (!data) return loading ? <LinearProgress sx={{ mt: 3 }} /> : null;

  const groups = byProject(data.releases ?? []);
  // A link may say the name; the picker works in ids.
  const picked = project
    ? (groups.find((g) => g.id === project) ??
      groups.find((g) => g.name === project))
    : undefined;
  const wanted = search.trim().toLowerCase();
  const shown = (project ? (picked ? [picked] : []) : groups)
    .map((g) => ({
      ...g,
      releases: g.releases.filter(
        (r) =>
          !wanted ||
          [g.name, r.name, r.version, r.commit ?? ""].some((s) =>
            s.toLowerCase().includes(wanted),
          ),
      ),
    }))
    .filter((g) => g.releases.length > 0);

  const pick = (id: string) => {
    setProject(id);
    history.replaceState(
      null,
      "",
      id ? `/releases?${new URLSearchParams({ project: id })}` : "/releases",
    );
  };

  return (
    <Section
      title="Releases"
      sub={
        <>
          Versions published by a <Mono>kind: release-push</Mono> step or{" "}
          <Mono>ciabatta releases push</Mono>. Click one to see and download its
          files. Retention never evicts these.
        </>
      }
      action={
        groups.length > 0 && (
          <Box sx={{ display: "flex", gap: 1.5, flexWrap: "wrap" }}>
            <TextField
              select
              size="small"
              label="Project"
              value={picked?.id ?? ""}
              onChange={(e) => pick(e.target.value)}
              slotProps={{
                select: { displayEmpty: true },
                inputLabel: { shrink: true },
              }}
              sx={{ minWidth: 200 }}
            >
              <MenuItem value="">All projects</MenuItem>
              {[...groups]
                .sort((a, b) => a.name.localeCompare(b.name))
                .map((g) => (
                  <MenuItem key={g.id} value={g.id}>
                    <ProjectName group={g} />
                  </MenuItem>
                ))}
            </TextField>
            <TextField
              size="small"
              type="search"
              label="Search"
              placeholder="Name, version or commit"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              slotProps={{ inputLabel: { shrink: true } }}
              sx={{ minWidth: 220 }}
            />
          </Box>
        )
      }
    >
      {groups.length === 0 ? (
        <NoData height={160}>
          No releases yet. Add a <Mono>kind: release-push</Mono> step to a
          workflow, or run <Mono>ciabatta releases push</Mono>.
        </NoData>
      ) : shown.length === 0 ? (
        <NoData height={160}>
          {project && !picked
            ? `No releases for project "${project}".`
            : "No release matches that search."}{" "}
          <Button
            size="small"
            onClick={() => {
              setSearch("");
              pick("");
            }}
          >
            Show everything
          </Button>
        </NoData>
      ) : (
        <Box sx={{ display: "grid", gap: 2.5 }}>
          {shown.map((g) => (
            <ProjectCard key={g.id} group={g} refreshKey={refreshKey} />
          ))}
        </Box>
      )}
    </Section>
  );
}

/** One project: what it has published, newest first. */
function ProjectCard({
  group,
  refreshKey,
}: {
  group: Group;
  refreshKey: number;
}) {
  const [page, setPage] = useState(0);
  const [perPage, setPerPage] = useState(PAGE_SIZES[0]);
  const [open, setOpen] = useState<string | null>(null);
  const { busy, failed, clear, run } = useDownloads();
  const { releases } = group;
  // A search or a refresh can leave fewer pages than the one being looked at.
  const last = Math.max(0, Math.ceil(releases.length / perPage) - 1);
  const at = Math.min(page, last);
  const files = releases.reduce((n, r) => n + r.files, 0);
  const size = releases.reduce((n, r) => n + r.size, 0);

  return (
    <Card sx={{ minWidth: 0 }}>
      <Box
        sx={{
          display: "flex",
          alignItems: "baseline",
          flexWrap: "wrap",
          columnGap: 1.5,
          px: 2,
          py: 1.25,
        }}
      >
        <Typography variant="h3">
          <ProjectName group={group} />
        </Typography>
        <Typography variant="body2" color="text.secondary">
          {count(releases.length, "release")} · {count(files, "file")} ·{" "}
          {human(size)}
        </Typography>
      </Box>
      {failed && (
        <Alert severity="error" onClose={clear} sx={{ mx: 2, mb: 1 }}>
          {failed}
        </Alert>
      )}
      <TableContainer>
        {/* Fixed widths, so the columns line up from one project to the next. */}
        <Table size="small" sx={{ tableLayout: "fixed", minWidth: 860 }}>
          <TableHead>
            <TableRow>
              <TableCell padding="checkbox" sx={{ width: 48 }} />
              <TableCell>Release</TableCell>
              <TableCell>Version</TableCell>
              <TableCell sx={{ width: "14%" }}>Published</TableCell>
              <TableCell sx={{ width: "14%" }}>Commit</TableCell>
              <TableCell align="right" sx={{ width: "9%" }}>
                Files
              </TableCell>
              <TableCell align="right" sx={{ width: "12%" }}>
                Size
              </TableCell>
              <TableCell sx={{ width: 160 }} />
            </TableRow>
          </TableHead>
          <TableBody>
            {releases.slice(at * perPage, (at + 1) * perPage).map((r) => {
              const isOpen = open === r.key;
              const toggle = () => setOpen(isOpen ? null : r.key);
              return (
                <Fragment key={r.key}>
                  <TableRow
                    hover
                    selected={isOpen}
                    onClick={toggle}
                    sx={{ cursor: "pointer" }}
                  >
                    <TableCell padding="checkbox">
                      <IconButton
                        size="small"
                        aria-expanded={isOpen}
                        aria-label={`Files in ${r.name} ${r.version}`}
                        onClick={(e) => {
                          e.stopPropagation();
                          toggle();
                        }}
                      >
                        <ExpandMoreIcon
                          fontSize="small"
                          sx={{
                            transform: isOpen ? "none" : "rotate(-90deg)",
                            transition: "transform 150ms",
                          }}
                        />
                      </IconButton>
                    </TableCell>
                    <TableCell sx={{ overflowWrap: "anywhere" }}>
                      <Mono>{r.name}</Mono>
                    </TableCell>
                    <TableCell sx={{ overflowWrap: "anywhere" }}>
                      <Mono>
                        <b>{r.version}</b>
                      </Mono>
                    </TableCell>
                    <TableCell>
                      <When at={r.created_at} />
                    </TableCell>
                    <TableCell>
                      <Mono title={r.commit ?? ""}>
                        {(r.commit ?? "").slice(0, 8) || "—"}
                      </Mono>
                    </TableCell>
                    <TableCell align="right">{r.files}</TableCell>
                    <TableCell align="right">{human(r.size)}</TableCell>
                    <TableCell align="right">
                      <DownloadButton
                        label="Download all"
                        title={`Download all of ${r.name} ${r.version} as a zip`}
                        busy={busy.has(r.key)}
                        onClick={() =>
                          run(r.key, `${r.name} ${r.version}`, () =>
                            downloadRelease(r),
                          )
                        }
                      />
                    </TableCell>
                  </TableRow>
                  <TableRow>
                    <TableCell
                      colSpan={8}
                      sx={{ p: 0, borderBottom: isOpen ? undefined : 0 }}
                    >
                      <Collapse in={isOpen} unmountOnExit>
                        <Files release={r} refreshKey={refreshKey} />
                      </Collapse>
                    </TableCell>
                  </TableRow>
                </Fragment>
              );
            })}
          </TableBody>
        </Table>
      </TableContainer>
      {releases.length > PAGE_SIZES[0] && (
        <TablePagination
          component="div"
          count={releases.length}
          page={at}
          rowsPerPage={perPage}
          rowsPerPageOptions={PAGE_SIZES}
          labelRowsPerPage="Releases per page"
          showFirstButton
          showLastButton
          onPageChange={(_, next) => {
            setPage(next);
            setOpen(null);
          }}
          onRowsPerPageChange={(e) => {
            setPerPage(Number(e.target.value));
            setPage(0);
            setOpen(null);
          }}
        />
      )}
    </Card>
  );
}

/** Which downloads are under way, and what went wrong with the last to fail. */
function useDownloads() {
  const [busy, setBusy] = useState<ReadonlySet<string>>(new Set());
  const [failed, setFailed] = useState<string | null>(null);
  const run = async (id: string, what: string, start: () => Promise<void>) => {
    setFailed(null);
    setBusy((b) => new Set(b).add(id));
    try {
      await start();
    } catch (e) {
      setFailed(`Couldn't download ${what}: ${(e as Error).message}`);
    } finally {
      setBusy((b) => {
        const next = new Set(b);
        next.delete(id);
        return next;
      });
    }
  };
  return { busy, failed, clear: () => setFailed(null), run };
}

function DownloadButton({
  label,
  title,
  busy,
  onClick,
}: {
  label: string;
  title: string;
  busy: boolean;
  onClick: () => void;
}) {
  return (
    <Button
      size="small"
      aria-label={title}
      title={title}
      disabled={busy}
      startIcon={busy ? <CircularProgress size={14} /> : <DownloadIcon />}
      onClick={(e) => {
        // The row it sits in opens on a click of its own.
        e.stopPropagation();
        onClick();
      }}
      sx={{ whiteSpace: "nowrap" }}
    >
      {label}
    </Button>
  );
}

/** A release's files, each with its own download. */
function Files({
  release,
  refreshKey,
}: {
  release: ProjectRelease;
  refreshKey: number;
}) {
  const { data, error } = useLoad(
    () =>
      api<{ artifacts: Artifact[] }>(
        `/api/projects/${encodeURIComponent(release.project)}/releases/${encodeURIComponent(release.key)}`,
      ),
    refreshKey,
  );
  const { busy, failed, clear, run } = useDownloads();

  if (error)
    return (
      <Alert severity="error" sx={{ m: 2 }}>
        {error}
      </Alert>
    );
  if (!data) return <LinearProgress />;

  return (
    <Box sx={{ bgcolor: "action.hover", pl: { xs: 1, sm: 6 }, pr: 1, py: 1 }}>
      {failed && (
        <Alert severity="error" onClose={clear} sx={{ mb: 1 }}>
          {failed}
        </Alert>
      )}
      <Table size="small" aria-label={`Files in ${release.version}`}>
        <TableHead>
          <TableRow>
            <TableCell>File</TableCell>
            <TableCell>SHA-256</TableCell>
            <TableCell align="right">Size</TableCell>
            <TableCell />
          </TableRow>
        </TableHead>
        <TableBody>
          {data.artifacts.length === 0 && (
            <EmptyRow colSpan={4}>This release has no files.</EmptyRow>
          )}
          {data.artifacts.map((a) => (
            <TableRow key={a.path}>
              <TableCell sx={{ wordBreak: "break-all" }}>
                <Mono>{a.path}</Mono>
              </TableCell>
              <TableCell>
                <Mono title={a.sha256}>{a.sha256?.slice(0, 12) || "—"}</Mono>
              </TableCell>
              <TableCell align="right" sx={{ whiteSpace: "nowrap" }}>
                {human(a.size)}
              </TableCell>
              <TableCell align="right">
                <DownloadButton
                  label="Download"
                  title={`Download ${a.path}`}
                  busy={busy.has(a.path)}
                  onClick={() =>
                    run(a.path, a.path, () =>
                      downloadArtifact(release.project, release.key, a.path),
                    )
                  }
                />
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </Box>
  );
}

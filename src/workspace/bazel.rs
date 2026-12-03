//! `build_backend: bazel` — let Bazel say which sub-workspace depends on which.
//!
//! A monorepo that already builds with Bazel has written its dependency graph
//! down once, precisely, in its `BUILD` files. Asking people to write it again
//! as `depends_on` entries is asking for the two to drift. With
//! `build_backend: bazel` in the root `ciabatta.yaml`, ciabatta stops reading
//! the edges between sub-workspaces from its own declarations and asks Bazel
//! instead:
//!
//! 1. `bazel query '//...:*' --output=graph` lists every target in the main
//!    repository and every edge between them, source files included.
//! 2. Each target belongs to the sub-workspace whose directory holds its
//!    package — the deepest one, so a member nested inside another owns its
//!    own packages.
//! 3. Sub-workspace *A* depends on *B* when some target of *A*'s reaches a
//!    target of *B*'s, directly or through packages no sub-workspace owns.
//!
//! Those edges then mean exactly what a bare `depends_on: [B]` means: *A*'s
//! `build` runs after *B*'s `build`, when *B* has one. Nothing else changes —
//! the steps, the graph drawing, the cache, the run itself are all the same;
//! only where the arrows between sub-workspaces come from is different.
//!
//! `build_backend: mixed` takes both: Bazel's edges *and* the declared ones,
//! for a repository only partly on Bazel, or with ordering Bazel can't see (a
//! deploy that has to follow a migration).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

/// Where the edges between sub-workspaces come from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuildBackend {
    /// `depends_on` and `needs`, as written. The default.
    #[default]
    Ciabatta,
    /// Bazel's build graph, and only that (plus a workflow's `self:` needs,
    /// which order workflows within one sub-workspace — something Bazel has
    /// no notion of).
    Bazel,
    /// Both: Bazel's edges, and the declared ones on top.
    Mixed,
}

impl BuildBackend {
    /// Whether declared `depends_on` / cross-workspace `needs` count.
    pub fn uses_declarations(self) -> bool {
        matches!(self, BuildBackend::Ciabatta | BuildBackend::Mixed)
    }

    /// Whether Bazel is asked.
    pub fn uses_bazel(self) -> bool {
        matches!(self, BuildBackend::Bazel | BuildBackend::Mixed)
    }

    /// As written in the config.
    pub fn as_str(self) -> &'static str {
        match self {
            BuildBackend::Ciabatta => "ciabatta",
            BuildBackend::Bazel => "bazel",
            BuildBackend::Mixed => "mixed",
        }
    }
}

/// The files that mark the root of a Bazel workspace.
const ROOT_MARKERS: &[&str] = &["MODULE.bazel", "REPO.bazel", "WORKSPACE.bazel", "WORKSPACE"];

/// The environment variable naming the Bazel binary, for a machine where it's
/// `bazelisk` or lives off `PATH`.
pub const BAZEL_BIN_ENV: &str = "CIABATTA_BAZEL";

/// The Bazel workspace `start` is in: the nearest directory at or above it
/// holding a `MODULE.bazel` (or one of the older markers).
pub fn find_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|dir| ROOT_MARKERS.iter().any(|m| dir.join(m).is_file()))
        .map(Path::to_path_buf)
}

/// Each sub-workspace's dependencies according to Bazel, by name.
///
/// `members` are `(name, absolute directory)`. Members with no Bazel package
/// of their own — or none with an edge out — are simply absent.
pub fn member_dependencies(
    workspace_root: &Path,
    members: &[(String, PathBuf)],
) -> Result<BTreeMap<String, Vec<String>>> {
    let Some(bazel_root) = find_root(workspace_root) else {
        bail!(
            "build_backend is set to use Bazel, but there's no MODULE.bazel (or WORKSPACE) at \
             or above {}.\n\
             Add one, or set `build_backend: ciabatta` in the root .ciabatta/ciabatta.yaml.",
            workspace_root.display()
        );
    };
    let graph = query_cached(&bazel_root)?;

    // Each member's directory as a Bazel package path ("" for the root).
    let owners: Vec<(String, String)> = members
        .iter()
        .filter_map(|(name, dir)| {
            let rel = dir.strip_prefix(&bazel_root).ok()?;
            Some((name.clone(), rel.to_string_lossy().replace('\\', "/")))
        })
        .collect();
    Ok(edges_between_members(&graph, &owners))
}

/// The targets and edges of a Bazel graph, as labels.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TargetGraph {
    pub nodes: BTreeSet<String>,
    /// Target → the targets it depends on.
    pub edges: BTreeMap<String, Vec<String>>,
}

/// Parse `bazel query --output=graph --nograph:factored`.
///
/// Each line is either a node, `"//pkg:name"`, or an edge,
/// `"//a:x" -> "//b:y"`. Anything else — the `digraph` header, attributes,
/// braces — is ignored.
pub fn parse_graph(text: &str) -> TargetGraph {
    let mut graph = TargetGraph::default();
    for line in text.lines() {
        let quoted: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
        match quoted.as_slice() {
            [node] => {
                graph.nodes.insert(normalize(node));
            }
            [from, to] if line.contains("->") => {
                let (from, to) = (normalize(from), normalize(to));
                graph.nodes.insert(from.clone());
                graph.nodes.insert(to.clone());
                graph.edges.entry(from).or_default().push(to);
            }
            _ => {}
        }
    }
    graph
}

/// `@@//a:b` and `@//a:b` are the main repository's `//a:b`.
fn normalize(label: &str) -> String {
    label.trim_start_matches('@').to_string()
}

/// The package of a main-repository label: `//a/b:c` → `a/b`, `//:c` → ``.
/// `None` for an external repository's label.
pub fn package_of(label: &str) -> Option<&str> {
    let rest = label.strip_prefix("//")?;
    Some(rest.split_once(':').map_or(rest, |(pkg, _)| pkg))
}

/// The member owning `package`: the deepest one whose directory holds it.
fn owner_of<'a>(package: &str, owners: &'a [(String, String)]) -> Option<&'a str> {
    owners
        .iter()
        .filter(|(_, dir)| {
            let dir = dir.as_str();
            dir.is_empty()
                || dir == "."
                || package == dir
                || package.starts_with(&format!("{dir}/"))
        })
        .max_by_key(|(_, dir)| if dir == "." { 0 } else { dir.len() + 1 })
        .map(|(name, _)| name.as_str())
}

/// Lift a target graph to the members that own its packages.
///
/// From each member's targets, walk the edges: a target in another member is
/// a dependency on that member (and the walk stops there — that member's own
/// dependencies are its business, and ciabatta follows them itself); a target
/// in the same member, or in a package nobody owns, is walked through.
pub fn edges_between_members(
    graph: &TargetGraph,
    owners: &[(String, String)],
) -> BTreeMap<String, Vec<String>> {
    let owner: HashMap<&str, Option<&str>> = graph
        .nodes
        .iter()
        .map(|label| {
            let owned = package_of(label).and_then(|pkg| owner_of(pkg, owners));
            (label.as_str(), owned)
        })
        .collect();

    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, _) in owners {
        let mut seen: HashSet<&str> = HashSet::new();
        let mut queue: Vec<&str> = graph
            .nodes
            .iter()
            .map(String::as_str)
            .filter(|label| owner.get(label).copied().flatten() == Some(name.as_str()))
            .collect();
        seen.extend(queue.iter().copied());
        let mut found: BTreeSet<String> = BTreeSet::new();
        while let Some(at) = queue.pop() {
            for next in graph.edges.get(at).into_iter().flatten() {
                let next = next.as_str();
                if !seen.insert(next) {
                    continue;
                }
                match owner.get(next).copied().flatten() {
                    Some(other) if other != name => {
                        found.insert(other.to_string());
                    }
                    _ => queue.push(next),
                }
            }
        }
        if !found.is_empty() {
            out.insert(name.clone(), found.into_iter().collect());
        }
    }
    out
}

// ─── Asking Bazel ───────────────────────────────────────────────────────────

/// Query results by Bazel root, with the fingerprint of the build files they
/// were read from. A daemon compiles graphs over and over; Bazel's answer only
/// changes when a `BUILD` file does.
fn memo() -> &'static Mutex<HashMap<PathBuf, (u64, TargetGraph)>> {
    static MEMO: OnceLock<Mutex<HashMap<PathBuf, (u64, TargetGraph)>>> = OnceLock::new();
    MEMO.get_or_init(Default::default)
}

fn query_cached(bazel_root: &Path) -> Result<TargetGraph> {
    let stamp = build_files_fingerprint(bazel_root);
    if let Some((at, graph)) = memo().lock().expect("bazel memo").get(bazel_root)
        && *at == stamp
    {
        return Ok(graph.clone());
    }
    let graph = parse_graph(&query(bazel_root)?);
    memo()
        .lock()
        .expect("bazel memo")
        .insert(bazel_root.to_path_buf(), (stamp, graph.clone()));
    Ok(graph)
}

/// Run the query.
fn query(bazel_root: &Path) -> Result<String> {
    let bin = std::env::var(BAZEL_BIN_ENV)
        .ok()
        .filter(|b| !b.trim().is_empty())
        .unwrap_or_else(|| "bazel".to_string());
    let output = std::process::Command::new(&bin)
        .current_dir(bazel_root)
        .args([
            "query",
            "//...:*",
            "--output=graph",
            "--nograph:factored",
            "--noshow_progress",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .with_context(|| {
            format!(
                "build_backend uses Bazel, but `{bin}` couldn't be started. Install Bazel (or \
                 Bazelisk), or point {BAZEL_BIN_ENV} at it."
            )
        })?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    // No `--keep_going`: a package that doesn't load is a package whose edges
    // are missing, and a graph quietly missing edges runs things out of order.
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: Vec<&str> = stderr.lines().rev().take(15).collect();
        bail!(
            "`{bin} query //...:*` failed in {} ({}), so the sub-workspace graph can't be \
             read from Bazel:\n{}",
            bazel_root.display(),
            output.status,
            tail.into_iter().rev().collect::<Vec<_>>().join("\n")
        );
    }
    Ok(stdout)
}

/// A cheap stamp of every file that can change Bazel's graph: `BUILD`,
/// `BUILD.bazel`, `*.bzl`, and the repository markers — path, size and
/// modification time.
fn build_files_fingerprint(root: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut stack = vec![root.to_path_buf()];
    let mut found: Vec<(PathBuf, u64, Option<std::time::SystemTime>)> = Vec::new();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                // Bazel's own output trees, and the usual heavy directories.
                if name.starts_with('.')
                    || name.starts_with("bazel-")
                    || name == "node_modules"
                    || name == "target"
                {
                    continue;
                }
                stack.push(entry.path());
            } else if kind.is_file()
                && (name == "BUILD"
                    || name == "BUILD.bazel"
                    || name.ends_with(".bzl")
                    || ROOT_MARKERS.contains(&name.as_ref()))
                && let Ok(meta) = entry.metadata()
            {
                found.push((entry.path(), meta.len(), meta.modified().ok()));
            }
        }
    }
    found.sort();
    found.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"digraph mygraph {
  node [shape=box];
  "//api:api"
  "//api:api" -> "//api:main.txt"
  "//api:api" -> "@@//common:common"
  "//api:api" -> "//proto:gen"
  "//web:web" -> "//api:api"
  "//web:web" -> "//shared/glue:glue"
  "//shared/glue:glue" -> "//common:util.txt"
  "//common:common" -> "//common:util.txt"
  "//proto:gen" -> "//proto:api.proto"
  "//:top" -> "//api:api"
}"#;

    fn owners(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(n, d)| (n.to_string(), d.to_string()))
            .collect()
    }

    #[test]
    fn graph_output_parses_into_nodes_and_edges() {
        let graph = parse_graph(SAMPLE);
        assert!(graph.nodes.contains("//common:common"));
        assert_eq!(
            graph.edges["//api:api"],
            ["//api:main.txt", "//common:common", "//proto:gen"]
        );
        assert!(!graph.nodes.iter().any(|n| n.contains("shape")));
    }

    #[test]
    fn packages_come_from_labels() {
        assert_eq!(package_of("//a/b:c"), Some("a/b"));
        assert_eq!(package_of("//:c"), Some(""));
        assert_eq!(package_of("//a"), Some("a"));
        assert_eq!(package_of("@rules_cc//cc:x"), None);
    }

    #[test]
    fn member_edges_follow_targets_through_unowned_packages() {
        let graph = parse_graph(SAMPLE);
        let deps = edges_between_members(
            &graph,
            &owners(&[
                ("api", "api"),
                ("common", "common"),
                ("proto", "proto"),
                ("web", "web"),
            ]),
        );
        assert_eq!(deps["api"], ["common", "proto"]);
        // web → api directly, and → common through `shared/glue`, which no
        // member owns. Not → proto: that's api's dependency, not web's.
        assert_eq!(deps["web"], ["api", "common"]);
        assert!(!deps.contains_key("common"));
        assert!(!deps.contains_key("proto"));
    }

    #[test]
    fn the_deepest_member_owns_a_package() {
        let graph = parse_graph(SAMPLE);
        // The root member owns everything no deeper member does — `shared/glue`
        // and `//:top` included.
        let deps = edges_between_members(
            &graph,
            &owners(&[("root", "."), ("api", "api"), ("common", "common")]),
        );
        assert_eq!(deps["api"], ["common", "root"]);
        assert_eq!(deps["root"], ["api", "common"]);
    }

    #[test]
    fn backend_spelling() {
        let parsed: BuildBackend = serde_yaml_ng::from_str("bazel").unwrap();
        assert_eq!(parsed, BuildBackend::Bazel);
        assert!(BuildBackend::Mixed.uses_bazel() && BuildBackend::Mixed.uses_declarations());
        assert!(!BuildBackend::Bazel.uses_declarations());
        assert!(!BuildBackend::default().uses_bazel());
    }
}

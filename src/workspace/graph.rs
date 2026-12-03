//! Compiling a named workflow into one cross-workspace graph.
//!
//! `ciabatta build` doesn't run "the build in this directory" — it collects
//! every `build` workflow in the monorepo, follows each one's declared
//! dependencies on other sub-workspaces, and produces a single graph that says
//! exactly what runs, in what order, and where each node came from.
//!
//! The compiled result is an ordinary [`ResolvedRun`], so the existing engine
//! executes it and the existing live view draws it — a workflow graph is just a
//! very well-labelled step DAG.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Result, bail};

use crate::run::{RunStep, validate_flowchart};

use super::{Member, Workflow, Workspace};

/// One (sub-workspace, workflow) pair pulled into the graph.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UnitId {
    /// The sub-workspace's name.
    pub member: String,
    /// The workflow's name within it.
    pub workflow: String,
}

impl std::fmt::Display for UnitId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.member, self.workflow)
    }
}

/// A compiled workflow graph: the steps to run, plus enough provenance to
/// explain each one.
#[derive(Debug, Clone, Default)]
pub struct WorkflowGraph {
    /// The workflow name(s) that were asked for (`build`, or `build` and
    /// `test` together). More than one compiles into a single graph rather
    /// than a sequence of them, so a step shared by both runs once.
    pub workflows: Vec<String>,
    /// Every (member, workflow) unit the closure pulled in, in dependency
    /// order.
    pub units: Vec<UnitId>,
    /// The compiled steps, with graph-wide unique names and cross-unit edges
    /// already wired in.
    pub steps: Vec<RunStep>,
    /// `.env` files to source, as paths relative to the monorepo root.
    pub env_files: Vec<String>,
    /// Variables every contributing workflow insists on.
    pub required_env: Vec<String>,
}

impl WorkflowGraph {
    /// Whether the graph has anything to run.
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// What to call this graph in output: the workflow, or all of them.
    pub fn label(&self) -> String {
        self.workflows.join(" + ")
    }

    /// The graph in dependency layers: everything in wave *n* can run once
    /// wave *n-1* is done. This is the shape the rendered graph is drawn in,
    /// and it's what makes the ordering legible at a glance.
    ///
    /// Recovery nodes belong to the step that routes to them rather than to a
    /// wave of their own, so they're left out here.
    pub fn waves(&self) -> Vec<Vec<&RunStep>> {
        // Background tasks are in the graph but not in the order: they are
        // started before the first wave and nothing waits for them, so putting
        // one in a wave would claim the next wave waits for it.
        let normal: Vec<&RunStep> = self
            .steps
            .iter()
            .filter(|s| !s.recover && !s.background)
            .collect();

        let mut placed: HashMap<&str, usize> = HashMap::new();
        let mut leftover: Vec<&RunStep> = Vec::new();
        let mut remaining: Vec<&RunStep> = normal.clone();
        let mut wave = 0;
        while !remaining.is_empty() {
            // Everything whose dependencies have already been placed forms the
            // next wave.
            let (ready, rest): (Vec<&RunStep>, Vec<&RunStep>) = remaining
                .iter()
                .partition(|s| s.needs.iter().all(|d| placed.contains_key(d.as_str())));

            if ready.is_empty() {
                // Can only happen if validation was skipped; emit the rest as a
                // final wave rather than looping forever.
                leftover = rest;
                break;
            }
            for step in &ready {
                placed.insert(step.name.as_str(), wave);
            }
            wave += 1;
            remaining = rest;
        }

        align_wave_groups(&normal, &mut placed);

        let mut waves: Vec<Vec<&RunStep>> =
            vec![Vec::new(); placed.values().max().map_or(0, |last| last + 1)];
        // Declaration order within a wave, as it always was.
        for step in &normal {
            if let Some(&at) = placed.get(step.name.as_str()) {
                waves[at].push(step);
            }
        }
        // Grouping can leave a wave with nothing in it; an empty wave says
        // nothing and would only be a gap.
        waves.retain(|wave| !wave.is_empty());
        if !leftover.is_empty() {
            waves.push(leftover);
        }
        waves
    }

    /// The steps contributed by one sub-workspace.
    pub fn steps_of<'a>(&'a self, member: &str) -> Vec<&'a RunStep> {
        self.steps
            .iter()
            .filter(|s| s.workspace.as_deref() == Some(member))
            .collect()
    }
}

/// Line up workflows that share a `wave_grouping`, as a last pass over waves
/// already computed from `needs`.
///
/// Within a group, the workflows that don't depend on another workflow of the
/// group are lined up: each moves later, as a whole, to start where the latest
/// of them starts. One that does depend on another member can never share its
/// wave — it has to come after it — so it isn't counted, and simply follows
/// whatever it waits on. Then every step is pushed after the steps it needs
/// again, so whatever waits on a moved workflow moves with it. Nothing ever
/// moves earlier, which is what keeps the rule — a step comes after
/// everything it needs — intact however the groups are drawn.
fn align_wave_groups<'a>(steps: &[&'a RunStep], placed: &mut HashMap<&'a str, usize>) {
    // The workflow a step came from: its cache id without the step's name.
    let unit_of = |step: &RunStep| {
        step.cache_id
            .as_deref()
            .and_then(|id| id.rsplit_once(':'))
            .map(|(unit, _)| unit.to_string())
    };
    let by_name: HashMap<&str, &RunStep> = steps.iter().map(|s| (s.name.as_str(), *s)).collect();
    let mut groups: BTreeMap<String, BTreeMap<String, Vec<&'a RunStep>>> = BTreeMap::new();
    for step in steps {
        if let (Some(group), Some(unit)) = (step.wave_group.clone(), unit_of(step)) {
            groups
                .entry(group)
                .or_default()
                .entry(unit)
                .or_default()
                .push(step);
        }
    }

    for units in groups.values() {
        // The workflows each one waits on, however indirectly.
        let upstream = |members: &[&RunStep]| {
            let mut seen: HashSet<&str> = HashSet::new();
            let mut stack: Vec<&str> = members
                .iter()
                .flat_map(|s| s.needs.iter().map(String::as_str))
                .collect();
            let mut found: HashSet<String> = HashSet::new();
            while let Some(name) = stack.pop() {
                if !seen.insert(name) {
                    continue;
                }
                if let Some(step) = by_name.get(name) {
                    if let Some(unit) = unit_of(step) {
                        found.insert(unit);
                    }
                    stack.extend(step.needs.iter().map(String::as_str));
                }
            }
            found
        };
        let free: Vec<&Vec<&RunStep>> = units
            .iter()
            .filter(|(unit, members)| {
                upstream(members)
                    .iter()
                    .all(|other| other == *unit || !units.contains_key(other))
            })
            .map(|(_, members)| members)
            .collect();
        let start = |members: &[&RunStep], placed: &HashMap<&str, usize>| {
            members
                .iter()
                .filter_map(|s| placed.get(s.name.as_str()).copied())
                .min()
                .unwrap_or(0)
        };
        let target = free.iter().map(|m| start(m, placed)).max().unwrap_or(0);
        for members in free {
            let shift = target - start(members, placed);
            for step in members {
                if let Some(at) = placed.get_mut(step.name.as_str()) {
                    *at += shift;
                }
            }
        }

        // Every step after what it needs, again. Terminates: the steps here
        // are the acyclic ones the waves were built from.
        loop {
            let mut pushed = false;
            for step in steps {
                let after = step
                    .needs
                    .iter()
                    .filter_map(|need| placed.get(need.as_str()))
                    .map(|at| at + 1)
                    .max()
                    .unwrap_or(0);
                if let Some(at) = placed.get_mut(step.name.as_str())
                    && *at < after
                {
                    *at = after;
                    pushed = true;
                }
            }
            if !pushed {
                break;
            }
        }
    }
}

/// Compile a workflow graph for the monorepo containing `start`.
///
/// The one call every caller needs: discover the workspace, build the graph,
/// and hand back both — the workspace because callers want to render tool
/// hints and provenance from it.
pub fn prepare(
    start: &std::path::Path,
    workflow: &str,
    selection: &Selection,
) -> Result<(Workspace, WorkflowGraph)> {
    let workspace = Workspace::discover(start)?;
    let graph = build(&workspace, workflow, selection)?;
    Ok((workspace, graph))
}

/// [`prepare`] for several workflows at once, compiled into one graph.
pub fn prepare_many(
    start: &std::path::Path,
    workflows: &[String],
    selection: &Selection,
) -> Result<(Workspace, WorkflowGraph)> {
    let workspace = Workspace::discover(start)?;
    let graph = build_many(&workspace, workflows, selection)?;
    Ok((workspace, graph))
}

/// Turn a compiled graph into the run the engine executes.
///
/// This is what lets a monorepo workflow reuse everything a run already has:
/// the same validation, the same terminal UI, the same live web view, the same
/// daemon-owned execution. A workflow *is* a run — one whose steps happened to
/// come from six different packages.
pub fn into_run(graph: WorkflowGraph) -> Result<crate::run::ResolvedRun> {
    let label = graph.label();
    let mut steps = graph.steps;
    resolve_transfer_refs(&mut steps)?;
    crate::run::validate_flowchart(&steps, &label)?;
    // The units come along: once the graph is flattened into steps, which
    // package's `build` a given step came from is recoverable but which
    // *workflows took part* is not, and that is what a run has to write down.
    let units = graph
        .units
        .iter()
        .map(|unit| crate::run::Unit {
            workspace: unit.member.clone(),
            workflow: unit.workflow.clone(),
        })
        .collect();
    Ok(crate::run::ResolvedRun {
        login: None,
        pre: None,
        post: None,
        required_env: graph.required_env,
        env_files: graph.env_files,
        env_levels: Vec::new(),
        steps: crate::run::topo_order(&steps),
        units,
    })
}

/// The name of the node [`insert_prefetch`] adds.
pub const PREFETCH_NODE: &str = "prefetch";

/// `--prefetch` (or `workspace.prefetch: true`): put a `prefetch` node at the
/// front of the graph that downloads everything the graph's registry pulls
/// fetch into the pull cache, before any other step starts.
///
/// Every step that needs nothing else is made to need `prefetch`, so the rest
/// of the graph waits for it; background tasks and `after:` actions are left
/// as they are. The pull steps themselves stay where they were, and copy from
/// the cache what the node just fetched instead of downloading it again.
///
/// Returns the names of the pull steps the node fetches; when there are none
/// the graph is left alone.
pub fn insert_prefetch(
    graph: &mut WorkflowGraph,
    config: &crate::config::CiabattaConfig,
) -> Result<Vec<String>> {
    // `from:` is resolved on a copy, so the node's own steps carry their
    // registry and path; `into_run` resolves the graph's again later.
    let mut resolved = graph.steps.clone();
    resolve_transfer_refs(&mut resolved)?;
    let fetches: Vec<RunStep> = resolved
        .into_iter()
        .filter(|step| !step.recover && crate::cache::pulls::fetchable(step, config))
        .collect();
    if fetches.is_empty() {
        return Ok(Vec::new());
    }
    if graph.steps.iter().any(|s| s.name == PREFETCH_NODE) {
        bail!(
            "This graph already has a step named '{PREFETCH_NODE}', which is the name --prefetch \
             gives the node it adds. Rename that step, or run with --no-prefetch."
        );
    }

    let names: Vec<String> = fetches.iter().map(|s| s.name.clone()).collect();
    for step in graph.steps.iter_mut() {
        if names.contains(&step.name) {
            step.prefetched = true;
        }
        if step.needs.is_empty() && !step.recover && !step.background && !step.after {
            step.needs.push(PREFETCH_NODE.to_string());
        }
    }
    graph.steps.insert(
        0,
        RunStep {
            name: PREFETCH_NODE.to_string(),
            kind: Some(PREFETCH_NODE.to_string()),
            description: Some(format!(
                "Download what {} registry pull(s) fetch into the pull cache, before anything \
                 else runs",
                names.len()
            )),
            prefetch: fetches,
            ..Default::default()
        },
    );
    Ok(names)
}

/// Resolve every `from:` back-reference, so a transfer step is self-contained
/// by the time anything executes it.
///
/// Push and pull are the same artifact in opposite directions, and a pull that
/// restates the registry and path is a pull that will eventually disagree with
/// the push. `from` says "the other end of this one" once.
fn resolve_transfer_refs(steps: &mut [RunStep]) -> Result<()> {
    // Collected up front: a step may reference one declared after it, and the
    // graph's order is dependency order, not declaration order.
    let sources: HashMap<String, RunStep> = steps
        .iter()
        .map(|step| (step.name.clone(), step.clone()))
        .collect();

    for step in steps.iter_mut() {
        let Some(reference) = step.from.clone() else {
            continue;
        };
        if step.direction().is_none() {
            bail!(
                "Step '{}' sets `from: {reference}` but has no transfer `kind`.                  Add `kind: pull` (or `kind: push`), or drop `from`.",
                step.name
            );
        }
        // A compiled graph names steps `<member>:<workflow>:<step>`, but a
        // workflow writes `from:` in its own terms — a sibling step, or
        // `<workflow>:<step>` for one next door. Match on the suffix so both
        // spellings land on the same node.
        let source = sources
            .get(&reference)
            .or_else(|| {
                let suffix = format!(":{reference}");
                let mut hits = sources
                    .iter()
                    .filter(|(name, _)| name.ends_with(&suffix))
                    .map(|(_, step)| step);
                let first = hits.next();
                // Ambiguous suffix → no guess. Better to ask for the full name
                // than to publish to the wrong place.
                match hits.next() {
                    Some(_) => None,
                    None => first,
                }
            })
            .ok_or_else(|| {
                let mut available: Vec<&String> = sources
                    .keys()
                    .filter(|name| {
                        sources[*name].direction() == Some(crate::run::Direction::Push)
                    })
                    .collect();
                available.sort();
                anyhow::anyhow!(
                    "Step '{}' sets `from: {reference}`, which names no step in this graph.                      Push steps available: {}.",
                    step.name,
                    if available.is_empty() {
                        "(none)".to_string()
                    } else {
                        available
                            .iter()
                            .map(|s| s.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    }
                )
            })?
            .clone();

        if source.name == step.name {
            bail!("Step '{}' sets `from` to itself.", step.name);
        }
        step.inherit_transfer(&source);
    }
    Ok(())
}

/// Settle a `from:` that names a push in another workflow, which needn't be in
/// this graph: fetching what `release` published shouldn't mean running `release`.
///
/// `<workflow>:<step>` looks in the step's own sub-workspace, and
/// `<member>:<workflow>:<step>` in that one. A reference that finds nothing here
/// is left for [`resolve_transfer_refs`], which knows the graph and reports it.
fn inherit_from_outside_the_graph(
    workspace: &Workspace,
    member: &Member,
    declared: &RunStep,
    compiled: &mut RunStep,
) {
    let Some(reference) = declared.from.as_deref() else {
        return;
    };
    let parts: Vec<&str> = reference.split(':').collect();
    let (owner, workflow, name) = match parts[..] {
        [workflow, name] => (Some(member), workflow, name),
        [owner, workflow, name] => (workspace.member(owner), workflow, name),
        _ => return,
    };
    let source = owner
        .and_then(|owner| owner.workflows.get(workflow))
        .and_then(|workflow| workflow.steps.iter().find(|s| s.name == name));
    if let Some(source) = source
        && !std::ptr::eq(source, declared)
    {
        compiled.inherit_transfer(source);
        compiled.from = None;
    }
}

/// Resolve every `cache.inputs_from` into the output patterns of the steps it
/// names, so planning and running a step need nothing but the step itself.
///
/// A named step has to be upstream — reached through `needs`, directly or by
/// way of its workflow — or its outputs could still be being written while
/// this step's inputs are hashed. With `solo` the steps it names may
/// not be in the graph at all; those are skipped, since what isn't run
/// can't be read from here.
fn resolve_inputs_from(steps: &mut [RunStep], solo: bool) -> Result<()> {
    let outputs: HashMap<String, Vec<String>> = steps
        .iter()
        .map(|s| {
            let outputs = s
                .cache
                .as_ref()
                .map(|c| c.outputs.clone())
                .unwrap_or_default();
            (s.name.clone(), outputs)
        })
        .collect();
    // Every name a step goes by: its node id and its cache id.
    let names: Vec<(String, String)> = steps
        .iter()
        .flat_map(|s| {
            let node = (s.name.clone(), s.name.clone());
            let cache = s.cache_id.clone().map(|id| (id, s.name.clone()));
            std::iter::once(node).chain(cache)
        })
        .collect();
    let needs: HashMap<String, Vec<String>> = steps
        .iter()
        .map(|s| (s.name.clone(), s.needs.clone()))
        .collect();
    let upstream_of = |start: &str| -> HashSet<String> {
        let mut seen = HashSet::new();
        let mut queue: Vec<&str> = needs
            .get(start)
            .map(|n| n.iter().map(|s| s.as_str()).collect())
            .unwrap_or_default();
        while let Some(at) = queue.pop() {
            if seen.insert(at.to_string()) {
                queue.extend(needs.get(at).into_iter().flatten().map(|s| s.as_str()));
            }
        }
        seen
    };

    for step in steps.iter_mut() {
        let Some(cache) = step.cache.as_mut() else {
            continue;
        };
        cache.upstream_outputs.clear();
        // A recovery node isn't planned or cached, and is entered through
        // `on_error` rather than after anything.
        if cache.inputs_from.is_empty() || step.recover {
            continue;
        }
        // A short name is read from where the step was written first: a
        // sibling in its own workflow, then a step of its own sub-workspace.
        let id = step.cache_id.clone().unwrap_or_else(|| step.name.clone());
        let mut scopes: Vec<String> = Vec::new();
        let mut parts: Vec<&str> = id.split(':').collect();
        while parts.len() > 1 {
            parts.pop();
            scopes.push(format!("{}:", parts.join(":")));
        }
        scopes.push(String::new());
        let ancestors = upstream_of(&step.name);

        for reference in cache.inputs_from.clone() {
            let found = scopes.iter().find_map(|scope| {
                let wanted = format!("{scope}{reference}");
                let mut hits: Vec<&String> = names
                    .iter()
                    .filter(|(name, _)| {
                        *name == wanted
                            || (scope.is_empty() && name.ends_with(&format!(":{reference}")))
                    })
                    .map(|(_, node)| node)
                    .collect();
                hits.sort();
                hits.dedup();
                (!hits.is_empty()).then_some(hits)
            });
            let node = match found.as_deref() {
                Some([one]) => (*one).clone(),
                Some(many) => bail!(
                    "Step '{}' reads `inputs_from: {reference}`, which could be any of {}. \
                     Name it in full, as `<member>:<workflow>:<step>`.",
                    step.name,
                    many.iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                None if solo => continue,
                None => bail!(
                    "Step '{}' reads `inputs_from: {reference}`, which names no step in this \
                     graph. Use a step's cache id, `<member>:<workflow>:<step>`.",
                    step.name
                ),
            };
            if node == step.name {
                bail!("Step '{}' lists itself in `inputs_from`.", step.name);
            }
            if !ancestors.contains(&node) {
                bail!(
                    "Step '{}' reads the outputs of '{node}' (`inputs_from: {reference}`), but \
                     doesn't run after it, so they could still be being written. Make its \
                     workflow need that one.",
                    step.name
                );
            }
            let produced = &outputs[&node];
            if produced.is_empty() {
                bail!(
                    "Step '{}' reads the outputs of '{node}' (`inputs_from: {reference}`), \
                     which declares no `cache.outputs` to read.",
                    step.name
                );
            }
            for pattern in produced {
                if !cache.upstream_outputs.contains(pattern) {
                    cache.upstream_outputs.push(pattern.clone());
                }
            }
        }
    }
    Ok(())
}

/// Which sub-workspaces to start from.
#[derive(Debug, Clone, Default)]
pub struct Selection {
    /// Only these members' workflows seed the graph (their dependencies are
    /// still pulled in). Empty means every member that defines the workflow.
    pub only: Vec<String>,
    /// Don't follow dependencies into other sub-workspaces — run just what was
    /// selected, for when you know the rest is already built.
    pub solo: bool,
    /// Variables this run sets beyond the environment ciabatta runs in — its
    /// `-e` flags and custom arguments — which satisfy a `required_env` like
    /// any other.
    pub provided: Vec<String>,
    /// Compile the graph to look at, not to run: a workflow whose
    /// `required_env` isn't set is compiled anyway rather than refused. For
    /// the read-only views — the cache page's plan — which never start a run,
    /// and which the daemon serves without the terminal's environment, so a
    /// project with a secret in `required_env` would otherwise not show at all.
    pub skip_env_check: bool,
}

/// Compile `workflow` across the monorepo into one graph.
///
/// Starts from every member that defines the workflow (or just `selection.only`
/// when given), pulls in each one's declared dependencies transitively, orders
/// the result, and validates it.
pub fn build(
    workspace: &Workspace,
    workflow: &str,
    selection: &Selection,
) -> Result<WorkflowGraph> {
    build_many(workspace, &[workflow.to_string()], selection)
}

/// Compile several workflows across the monorepo into one graph.
///
/// `ciabatta run build test` is not "build, then test" — it's one graph
/// containing both, so a package's build still runs before anything that
/// depends on it and nothing gets executed twice for being wanted twice.
pub fn build_many(
    workspace: &Workspace,
    workflows: &[String],
    selection: &Selection,
) -> Result<WorkflowGraph> {
    if workflows.is_empty() {
        bail!("No workflow named. Run `ciabatta list` to see what this workspace defines.");
    }

    let mut seeds: Vec<UnitId> = Vec::new();
    for workflow in workflows {
        for seed in seed_units(workspace, workflow, selection)? {
            push_unique(&mut seeds, seed);
        }
    }

    // Resolve the transitive closure, recording each unit's direct dependencies
    // as we go so the edge wiring below doesn't have to re-derive them.
    let mut deps: BTreeMap<UnitId, Vec<UnitId>> = BTreeMap::new();
    // The Bazel targets each unit waits for; each becomes a node of its own.
    let mut targets: BTreeMap<UnitId, Vec<String>> = BTreeMap::new();
    let mut queue: Vec<UnitId> = seeds.clone();
    while let Some(unit) = queue.pop() {
        if deps.contains_key(&unit) {
            continue;
        }
        let direct = if selection.solo {
            Vec::new()
        } else {
            let (units, labels) = unit_edges(workspace, &unit)?;
            if !labels.is_empty() {
                targets.insert(unit.clone(), labels);
            }
            units
        };
        for dep in &direct {
            if !deps.contains_key(dep) {
                queue.push(dep.clone());
            }
        }
        deps.insert(unit, direct);
    }

    // Background targets are pulled in but never ordered: `needs` says "wait for
    // this", `background` says "have this running", and only the first is an
    // edge. They are resolved after the closure so a unit reached both ways can
    // be caught rather than compiled twice under the same node ids.
    let mut background: Vec<UnitId> = Vec::new();
    let mut after: Vec<UnitId> = Vec::new();
    for unit in deps.keys() {
        let (_, workflow) = resolve(workspace, unit)?;
        // After actions resolve the same way, and as strictly: a clean-up that
        // silently never ran is found out only once what it cleans has piled up.
        for spec in &workflow.after {
            let Some(target) = parse_dependency(workspace, unit, spec, true)? else {
                continue;
            };
            if &target == unit {
                bail!(
                    "Workflow '{}' in sub-workspace '{}' lists itself as an after action.",
                    unit.workflow,
                    unit.member
                );
            }
            push_unique(&mut after, target);
        }
        for spec in &workflow.background {
            // Strict: naming a background target that doesn't exist is a typo,
            // and a silently absent mock API is a test run that fails for a
            // reason nobody will connect to this line.
            let Some(target) = parse_dependency(workspace, unit, spec, true)? else {
                continue;
            };
            if &target == unit {
                bail!(
                    "Workflow '{}' in sub-workspace '{}' lists itself as a background target.",
                    unit.workflow,
                    unit.member
                );
            }
            push_unique(&mut background, target);
        }
    }

    for unit in &background {
        if deps.contains_key(unit) {
            bail!(
                "'{unit}' is both a background target and part of the graph this run \
                 executes.\n\n\
                 It cannot be both: a background target is started and never waited for, \
                 and a graph unit is waited for by whatever needs it. Something would have \
                 to give, and guessing which is worse than saying so.\n\n\
                 Either drop it from `background:`, or run a workflow that doesn't include it."
            );
        }
    }
    for unit in &after {
        if deps.contains_key(unit) || background.contains(unit) {
            bail!(
                "'{unit}' is both an after action and part of the graph this run executes.\n\n\
                 An after action runs once everything else is over, so it can't also be \
                 something the run waits for or keeps running beside it.\n\n\
                 Either drop it from `after:`, or run a workflow that doesn't include it."
            );
        }
    }

    let order = topological_order(&deps).map_err(|e| match workspace.build_backend {
        super::bazel::BuildBackend::Ciabatta => e,
        backend => e.context(format!(
            "build_backend is '{}': edges between sub-workspaces come from Bazel's build graph{}, \
             so a cycle here means targets in these sub-workspaces depend on each other \
             (often through a package that belongs to the root). Move those targets, or nest \
             a sub-workspace around them.",
            backend.as_str(),
            match backend {
                super::bazel::BuildBackend::Mixed => " as well as from depends_on / needs",
                _ => "",
            }
        )),
    })?;
    let mut graph = compile(
        workspace,
        workflows,
        &order,
        &background,
        &after,
        &deps,
        &targets,
        &selection.provided,
        selection.skip_env_check,
    )?;
    resolve_inputs_from(&mut graph.steps, selection.solo)?;
    Ok(graph)
}

/// The units the graph starts from, honouring `--only` and reporting clearly
/// when nothing matches.
fn seed_units(workspace: &Workspace, workflow: &str, selection: &Selection) -> Result<Vec<UnitId>> {
    if selection.only.is_empty() {
        let seeds: Vec<UnitId> = workspace
            .providers(workflow)
            .into_iter()
            .map(|m| UnitId {
                member: m.name.clone(),
                workflow: workflow.to_string(),
            })
            .collect();
        if seeds.is_empty() {
            let available = workspace.workflow_names();
            bail!(
                "No sub-workspace defines a '{}' workflow.{}",
                workflow,
                if available.is_empty() {
                    "\nNo workflows are defined anywhere yet — run `ciabatta init --lib` in a package to add one.".to_string()
                } else {
                    format!("\nAvailable workflows: {}.", available.join(", "))
                }
            );
        }
        return Ok(seeds);
    }

    let mut seeds = Vec::new();
    for name in &selection.only {
        let member = workspace.member(name).ok_or_else(|| {
            let mut names: Vec<&str> = workspace.members.iter().map(|m| m.name.as_str()).collect();
            names.sort();
            anyhow::anyhow!(
                "No sub-workspace named '{}'. Known sub-workspaces: {}.",
                name,
                if names.is_empty() {
                    "(none)".to_string()
                } else {
                    names.join(", ")
                }
            )
        })?;
        if !member.has_workflow(workflow) {
            let mut have: Vec<&str> = member.workflows.keys().map(|s| s.as_str()).collect();
            have.sort();
            bail!(
                "Sub-workspace '{}' has no '{}' workflow. It defines: {}.",
                name,
                workflow,
                if have.is_empty() {
                    "(none)".to_string()
                } else {
                    have.join(", ")
                }
            );
        }
        seeds.push(UnitId {
            member: member.name.clone(),
            workflow: workflow.to_string(),
        });
    }
    Ok(seeds)
}

/// Look up a unit's member and workflow together, with a message that names
/// both when either is missing.
fn resolve<'a>(workspace: &'a Workspace, unit: &UnitId) -> Result<(&'a Member, &'a Workflow)> {
    let member = workspace
        .member(&unit.member)
        .ok_or_else(|| anyhow::anyhow!("No sub-workspace named '{}'.", unit.member))?;
    let workflow = member.workflows.get(&unit.workflow).ok_or_else(|| {
        anyhow::anyhow!(
            "Sub-workspace '{}' has no '{}' workflow.",
            unit.member,
            unit.workflow
        )
    })?;
    Ok((member, workflow))
}

/// One thing a unit waits for: another (sub-workspace, workflow) unit, or a
/// Bazel target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dep {
    Unit(UnitId),
    /// A canonical Bazel label (see [`super::bazel::canonical`]).
    Bazel(String),
}

/// The units a given unit depends on — see [`unit_edges`], whose first half
/// this is.
pub(crate) fn unit_dependencies(workspace: &Workspace, unit: &UnitId) -> Result<Vec<UnitId>> {
    unit_edges(workspace, unit).map(|(units, _)| units)
}

/// Everything a unit waits for: other units, and Bazel targets.
///
/// Under `build_backend: ciabatta`, its `[workspace] depends_on` (which
/// applies to every workflow the member defines) and the workflow's own
/// `needs`. Under `bazel`, Bazel's edges between sub-workspaces in their
/// place, plus `self:` needs and any entry that names a Bazel target. Under
/// `mixed`, all of it, resolved together: an entry names a ciabatta workflow
/// when there is one by that name, and a Bazel target otherwise. See
/// [`super::bazel`].
pub(crate) fn unit_edges(
    workspace: &Workspace,
    unit: &UnitId,
) -> Result<(Vec<UnitId>, Vec<String>)> {
    let (member, workflow) = resolve(workspace, unit)?;
    let mut units: Vec<UnitId> = Vec::new();
    let mut targets: Vec<String> = Vec::new();
    let backend = workspace.build_backend;
    let mut take = |dep: Option<Dep>| match dep {
        Some(Dep::Unit(dep)) => push_unique(&mut units, dep),
        Some(Dep::Bazel(label)) if !targets.contains(&label) => targets.push(label),
        _ => {}
    };

    // Sub-workspace-level dependencies are the "we always need these first"
    // declaration; a member that doesn't happen to define this workflow simply
    // has nothing to contribute to it.
    for spec in &member.meta.depends_on {
        take(dependency_of(workspace, unit, spec, false)?);
    }
    // Workflow-level `needs` name a specific thing to run, so a missing target
    // is a mistake worth reporting rather than a silent no-op.
    for spec in &workflow.needs {
        take(dependency_of(workspace, unit, spec, true)?);
    }
    // Bazel's edges mean what a bare `depends_on` entry means: that member's
    // workflow of the same name, when it has one.
    if backend.uses_bazel() {
        let deps = workspace.bazel_dependencies()?;
        for name in deps.get(&member.name).into_iter().flatten() {
            take(parse_dependency(workspace, unit, name, false)?.map(Dep::Unit));
        }
    }

    if units.iter().any(|d| d == unit) {
        bail!(
            "Sub-workspace '{}' declares a dependency on its own '{}' workflow.",
            unit.member,
            unit.workflow
        );
    }
    Ok((units, targets))
}

/// Resolve one `depends_on` / `needs` entry under the workspace's
/// `build_backend`.
///
/// * A Bazel label (`//pkg:t`, `@repo//pkg:t`) is a Bazel target, under
///   `bazel` or `mixed`. Under `ciabatta` it's an error that says how to turn
///   Bazel on.
/// * `self:<workflow>` is always ciabatta's.
/// * Anything else, under `ciabatta`, is a sub-workspace as it always was.
///   Under `bazel` it's read as Bazel's short spelling (`proto:gen` is
///   `//proto:gen`) and dropped when there is no such target — Bazel draws
///   the edges between sub-workspaces itself. Under `mixed` a ciabatta
///   workflow by that name wins, and a Bazel target is the fallback; `ciabatta
///   self lint` reports a name that could be both.
pub(crate) fn dependency_of(
    workspace: &Workspace,
    from: &UnitId,
    spec: &str,
    strict: bool,
) -> Result<Option<Dep>> {
    use super::bazel::{self, BuildBackend};
    let spec = spec.trim();
    let backend = workspace.build_backend;

    if bazel::is_label(spec) {
        if !backend.uses_bazel() {
            bail!(
                "Sub-workspace '{}' depends on '{spec}', which is a Bazel label, but \
                 build_backend is 'ciabatta'.\n\
                 Set `build_backend: mixed` (or `bazel`) in the root .ciabatta/ciabatta.yaml \
                 to depend on Bazel targets.",
                from.member
            );
        }
        let label = bazel::canonical(spec);
        if !workspace.bazel()?.has(&label) {
            bail!(
                "Sub-workspace '{}' depends on '{spec}', but Bazel has no target {label}.",
                from.member
            );
        }
        return Ok(Some(Dep::Bazel(label)));
    }
    if spec.starts_with("self:") {
        return Ok(parse_dependency(workspace, from, spec, strict)?.map(Dep::Unit));
    }

    let as_bazel = || -> Result<Option<String>> {
        let Some(label) = bazel::short_form(spec) else {
            return Ok(None);
        };
        Ok(workspace.bazel()?.has(&label).then_some(label))
    };
    match backend {
        BuildBackend::Ciabatta => {
            Ok(parse_dependency(workspace, from, spec, strict)?.map(Dep::Unit))
        }
        BuildBackend::Bazel => Ok(as_bazel()?.map(Dep::Bazel)),
        BuildBackend::Mixed => match parse_dependency(workspace, from, spec, strict) {
            Ok(Some(unit)) => Ok(Some(Dep::Unit(unit))),
            // A bare sub-workspace with no workflow of this name: not
            // involved, as ever — unless it's no sub-workspace at all.
            Ok(None) => Ok(None),
            Err(ciabatta) => match as_bazel()? {
                Some(label) => Ok(Some(Dep::Bazel(label))),
                None => Err(ciabatta.context(format!(
                    "build_backend is 'mixed', and '{spec}' isn't a Bazel target either ({} \
                     doesn't exist)",
                    bazel::short_form(spec).unwrap_or_default()
                ))),
            },
        },
    }
}

/// Parse one dependency spec.
///
/// * `"proto"` — that sub-workspace's workflow of the *same name* as the one
///   being run. Missing is fine: it just has no part in this workflow.
/// * `"proto:generate"` — one specific workflow. Missing is an error.
/// * `"self:generate"` — another workflow in the same sub-workspace.
///
/// `strict` controls whether an absent same-name workflow is an error, which is
/// what separates workflow `needs` from blanket `depends_on`.
pub(crate) fn parse_dependency(
    workspace: &Workspace,
    from: &UnitId,
    spec: &str,
    strict: bool,
) -> Result<Option<UnitId>> {
    let spec = spec.trim();
    if spec.is_empty() {
        bail!(
            "Sub-workspace '{}' has an empty dependency entry.",
            from.member
        );
    }

    let (member_name, workflow_name) = match spec.split_once(':') {
        Some((m, w)) => {
            let member = if m.trim() == "self" {
                from.member.as_str()
            } else {
                m.trim()
            };
            (member, w.trim().to_string())
        }
        None => (spec, from.workflow.clone()),
    };

    let Some(member) = workspace.member(member_name) else {
        let mut names: Vec<&str> = workspace.members.iter().map(|m| m.name.as_str()).collect();
        names.sort();
        bail!(
            "Sub-workspace '{}' depends on '{}', but no sub-workspace is named '{}'.\n\
             Known sub-workspaces: {}.",
            from.member,
            spec,
            member_name,
            if names.is_empty() {
                "(none)".to_string()
            } else {
                names.join(", ")
            }
        );
    };

    if !member.has_workflow(&workflow_name) {
        // An explicit `member:workflow` that doesn't exist is always a mistake;
        // a bare `member` that has no workflow of this name is just not
        // involved in it.
        if strict || spec.contains(':') {
            let mut have: Vec<&str> = member.workflows.keys().map(|s| s.as_str()).collect();
            have.sort();
            bail!(
                "Sub-workspace '{}' depends on '{}', but '{}' defines no '{}' workflow. It defines: {}.",
                from.member,
                spec,
                member.name,
                workflow_name,
                if have.is_empty() {
                    "(none)".to_string()
                } else {
                    have.join(", ")
                }
            );
        }
        return Ok(None);
    }

    Ok(Some(UnitId {
        member: member.name.clone(),
        workflow: workflow_name,
    }))
}

fn push_unique(out: &mut Vec<UnitId>, unit: UnitId) {
    if !out.contains(&unit) {
        out.push(unit);
    }
}

/// Order the units so dependencies always come before their dependents,
/// reporting the actual cycle when there isn't such an order.
fn topological_order(deps: &BTreeMap<UnitId, Vec<UnitId>>) -> Result<Vec<UnitId>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        Unvisited,
        InProgress,
        Done,
    }

    let mut marks: BTreeMap<&UnitId, Mark> = deps.keys().map(|u| (u, Mark::Unvisited)).collect();
    let mut order: Vec<UnitId> = Vec::with_capacity(deps.len());

    // Depth-first, emitting each unit after everything it depends on. The
    // in-progress stack doubles as the cycle to report.
    fn visit<'a>(
        unit: &'a UnitId,
        deps: &'a BTreeMap<UnitId, Vec<UnitId>>,
        marks: &mut BTreeMap<&'a UnitId, Mark>,
        path: &mut Vec<&'a UnitId>,
        order: &mut Vec<UnitId>,
    ) -> Result<()> {
        match marks.get(unit) {
            Some(Mark::Done) => return Ok(()),
            Some(Mark::InProgress) => {
                let start = path.iter().position(|u| *u == unit).unwrap_or(0);
                let cycle: Vec<String> = path[start..]
                    .iter()
                    .map(|u| u.to_string())
                    .chain(std::iter::once(unit.to_string()))
                    .collect();
                bail!(
                    "Sub-workspace dependencies form a cycle: {}.\n\
                     Break it by removing one of those depends_on / needs entries.",
                    cycle.join(" → ")
                );
            }
            _ => {}
        }

        // `deps` owns the keys, so re-borrow the stored key to get the lifetime
        // the marks map needs.
        let Some((key, edges)) = deps.get_key_value(unit) else {
            return Ok(());
        };
        marks.insert(key, Mark::InProgress);
        path.push(key);
        for dep in edges {
            visit(dep, deps, marks, path, order)?;
        }
        path.pop();
        marks.insert(key, Mark::Done);
        order.push(key.clone());
        Ok(())
    }

    for unit in deps.keys() {
        let mut path: Vec<&UnitId> = Vec::new();
        visit(unit, deps, &mut marks, &mut path, &mut order)?;
    }
    Ok(order)
}

/// Turn ordered units into steps: rename each step to a graph-wide unique id,
/// stamp it with its origin, and wire the cross-unit edges.
#[allow(clippy::too_many_arguments)]
fn compile(
    workspace: &Workspace,
    workflow_names: &[String],
    order: &[UnitId],
    background: &[UnitId],
    after: &[UnitId],
    deps: &BTreeMap<UnitId, Vec<UnitId>>,
    targets: &BTreeMap<UnitId, Vec<String>>,
    provided: &[String],
    skip_env_check: bool,
) -> Result<WorkflowGraph> {
    // A member usually contributes one workflow, and `api:compile` reads far
    // better than `api:build:compile`. Only disambiguate where it's needed.
    let mut per_member: HashMap<&str, usize> = HashMap::new();
    for unit in order.iter().chain(background).chain(after) {
        *per_member.entry(unit.member.as_str()).or_insert(0) += 1;
    }

    let node_id = |unit: &UnitId, step: &str| -> String {
        if per_member.get(unit.member.as_str()).copied().unwrap_or(0) > 1 {
            format!("{}:{}:{}", unit.member, unit.workflow, step)
        } else {
            format!("{}:{}", unit.member, step)
        }
    };

    let mut graph = WorkflowGraph {
        workflows: workflow_names.to_vec(),
        units: order.to_vec(),
        ..Default::default()
    };
    // The exit steps of each unit — what a dependent unit has to wait for.
    let mut exits: HashMap<&UnitId, Vec<String>> = HashMap::new();

    // Bazel targets named as dependencies: a node each, ordered among
    // themselves by Bazel's own graph, ahead of the units that wait for them.
    // Those a step names in its own `needs` join them, waited on by that step alone.
    let mut step_labels: Vec<String> = Vec::new();
    for unit in order.iter().chain(background).chain(after) {
        let (member, workflow) = resolve(workspace, unit)?;
        for step in &workflow.steps {
            for dep in step.needs.iter().filter(|d| super::bazel::is_label(d)) {
                step_labels.push(step_label(workspace, member, unit, &step.name, dep)?);
            }
        }
    }
    let labels: Vec<String> = targets
        .values()
        .flatten()
        .cloned()
        .chain(step_labels)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if !labels.is_empty() {
        let bazel = workspace.bazel()?;
        let order = bazel.order(&labels);
        for label in &labels {
            graph.steps.push(bazel_node(
                workspace,
                label,
                bazel.owner(label),
                order.get(label).cloned().unwrap_or_default(),
            ));
        }
    }

    for unit in order {
        let (member, workflow) = resolve(workspace, unit)?;

        if workflow.steps.is_empty() {
            bail!(
                "Workflow '{}' in sub-workspace '{}' has no steps. Give it a `steps:` \
                 list with at least one entry, or remove it.",
                unit.workflow,
                unit.member
            );
        }

        // What this unit waits on: every dependency unit's exit steps, and
        // the Bazel targets it names.
        let mut incoming: Vec<String> = deps
            .get(unit)
            .map(|list| {
                list.iter()
                    .filter_map(|dep| exits.get(dep))
                    .flatten()
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        incoming.extend(targets.get(unit).into_iter().flatten().cloned());

        // Steps nothing else in this unit depends on are its exits; steps that
        // depend on nothing are its entries, and inherit the incoming edges.
        let depended_on: HashSet<&str> = workflow
            .steps
            .iter()
            .flat_map(|s| s.needs.iter().map(|n| n.as_str()))
            .filter(|n| !super::bazel::is_label(n))
            .collect();

        let mut unit_exits: Vec<String> = Vec::new();
        for step in &workflow.steps {
            let mut compiled = step.clone();
            compiled.name = node_id(unit, &step.name);
            compiled.cache_id = Some(format!("{}:{}:{}", unit.member, unit.workflow, step.name));
            compiled.wave_group = workflow.wave_grouping.clone();
            compiled.workspace = Some(member.name.clone());
            compiled.cwd = Some(member.rel.clone());
            if let Some(label) = compiled.bazel.as_deref() {
                compiled.bazel = Some(super::bazel::step_target(label));
            }
            compiled.fill_bazel_action();
            inherit_from_outside_the_graph(workspace, member, step, &mut compiled);

            // Rewrite in-workflow edges to the new ids, and check them here so
            // the error names the workflow the typo is actually in.
            // Bazel labels are edges to the target's node, set aside so the
            // step still counts as an entry when they're all it needs.
            let (labelled, in_workflow): (Vec<&String>, Vec<&String>) = step
                .needs
                .iter()
                .partition(|dep| super::bazel::is_label(dep));
            compiled.needs = in_workflow
                .into_iter()
                .map(|dep| {
                    if !workflow.steps.iter().any(|s| &s.name == dep) {
                        bail!(
                            "Step '{}' of workflow '{}' in sub-workspace '{}' needs '{}', which \
                             is not a step in that workflow.\n\
                             Depend on another sub-workspace with [workspace] depends_on or the \
                             workflow's own `needs`.",
                            step.name,
                            unit.workflow,
                            unit.member,
                            dep
                        );
                    }
                    Ok(node_id(unit, dep))
                })
                .collect::<Result<Vec<_>>>()?;
            for target in [step.on_error.as_deref(), step.retry.as_deref()]
                .into_iter()
                .flatten()
            {
                if !workflow.steps.iter().any(|s| s.name == target) {
                    bail!(
                        "Step '{}' of workflow '{}' in sub-workspace '{}' routes to '{}', which \
                         is not a step in that workflow.",
                        step.name,
                        unit.workflow,
                        unit.member,
                        target
                    );
                }
            }
            compiled.on_error = step.on_error.as_deref().map(|t| node_id(unit, t));
            compiled.retry = step.retry.as_deref().map(|t| node_id(unit, t));

            // Entry steps of the unit wait for everything the unit depends on.
            // Recovery nodes are entered through `on_error`, never the success
            // DAG, so they take no incoming edges.
            if compiled.needs.is_empty() && !compiled.recover {
                compiled.needs = incoming.clone();
            }
            for label in labelled.into_iter().map(|l| super::bazel::canonical(l)) {
                if !compiled.needs.contains(&label) {
                    compiled.needs.push(label);
                }
            }

            // Requirements and environment cascade: sub-workspace → workflow →
            // step, with the most specific written last.
            compiled.requires = merge_unique(
                &member.meta.requires,
                &merge_unique(&workflow.requires, &step.requires),
            );
            // monorepo root → sub-workspace → workflow → step, most specific
            // written last so it wins.
            let mut env = workspace.env.clone();
            env.extend(member.meta.env.clone());
            compiled.env = env;
            compiled.required_env = workflow.required_env.clone();
            // The workflow's `env` names variables rather than setting them:
            // their values come from the run's environment, which the `.env`
            // search (and so the elected profile) decides.
            compiled.declared_env = workflow.env.clone();

            // The files this step's workflow names. The workspaces' own `.env`
            // files aren't listed per step: the run searches them once, from
            // where it was started up to the root (`run::with_env_levels`).
            compiled.env_files = Vec::new();
            for file in &workflow.env_file {
                let path = join_rel(&member.rel, file);
                if !compiled.env_files.contains(&path) {
                    compiled.env_files.push(path);
                }
            }

            // Tags cascade the same way, and unlike env they accumulate: a step
            // in a package tagged "backend", in a workflow tagged "slow", is
            // both — so `--filter tag:backend` finds it without every step
            // having to repeat its package's labels.
            compiled.tags =
                merge_unique(&member.meta.tags, &merge_unique(&workflow.tags, &step.tags));

            // Ownership falls back through the same chain, so a step written by
            // whoever owns the package doesn't have to repeat their name.
            if compiled.owner.is_none() {
                compiled.owner = workflow.owner.clone().or_else(|| member.meta.owner.clone());
            }

            // The workflow's cache settings fold into each of its steps, under
            // whatever the step declared for itself. Doing it here means that
            // by the time anything plans or executes a step, the step carries
            // the whole answer — nothing downstream has to know which workflow
            // it came from to work out what it reads.
            if let Some(from_workflow) = workflow.cache.as_ref() {
                let mut merged = from_workflow.clone();
                if let Some(own) = compiled.cache.as_ref() {
                    crate::cache::graph::layer_over(&mut merged, own);
                }
                compiled.cache = Some(merged);
            }

            if !depended_on.contains(step.name.as_str()) && !compiled.recover {
                unit_exits.push(compiled.name.clone());
            }
            graph.steps.push(compiled);
        }

        // A unit whose every step feeds another (a pure cycle) can't happen
        // here — validation rejects those — but an all-recovery workflow could
        // leave no exits, in which case dependents simply don't wait on it.
        exits.insert(unit, unit_exits);

        // A member's `.env` belongs to that member's steps and to nothing else
        // — it rides on `compiled.env_files` above rather than being poured
        // into one shared map where every other package would read it too.
        //
        // A workflow that can't run without certain variables has to be able to
        // get them from *somewhere*, and "somewhere" includes every workspace
        // enclosing this one: that is what resolving upwards means. Asking each
        // package to document a variable its parent already documents would be
        // asking the same question once per package, and refusing to build over
        // it — which is what this used to do — makes a shared `API_URL`
        // impossible to declare once. Checked here because this is the only
        // place the member, its chain, and the requirement are all in scope.
        if !workflow.required_env.is_empty() && !skip_env_check {
            let missing = crate::environment::files::unaccounted_for(
                &env_layers(workspace, member),
                &workflow.required_env,
                provided,
            );
            if !missing.is_empty() {
                return Err(crate::environment::files::MissingEnv {
                    workflow: unit.workflow.clone(),
                    workspace: member.name.clone(),
                    rel: member.rel.clone(),
                    vars: missing.into_iter().map(String::from).collect(),
                }
                .into());
            }
        }

        for var in &workflow.required_env {
            if !graph.required_env.contains(var) {
                graph.required_env.push(var.clone());
            }
        }
    }

    // Background units, compiled after everything else so their nodes land at
    // the end of the step list — which is also the order `into_run` preserves,
    // and so the order they are launched in.
    //
    // Their steps keep the `needs` edges they have *among themselves*: a
    // database that has to be up before the app that talks to it is a real
    // ordering, and it is the referenced workflow's own business. What they
    // never get is an edge to or from the graph proper — nothing in the run
    // waits for any of them, which is the whole point.
    //
    // After actions are compiled the same way, last of all. Their first steps
    // are wired to the graph's last ones — the steps nothing else waits for —
    // so every drawing of the graph puts them at the end, where they run. The
    // engine runs them in a pass of their own once the rest is over (see
    // `RunStep::after`), so those edges never hold one back after a failure.
    let sinks: Vec<String> = {
        let main: Vec<&RunStep> = graph
            .steps
            .iter()
            .filter(|s| !s.recover && !s.background)
            .collect();
        main.iter()
            .filter(|s| !main.iter().any(|o| o.needs.contains(&s.name)))
            .map(|s| s.name.clone())
            .collect()
    };
    let extras = background
        .iter()
        .map(|unit| (unit, false))
        .chain(after.iter().map(|unit| (unit, true)));
    for (unit, is_after) in extras {
        let role = match is_after {
            true => "an after action",
            false => "a background target",
        };
        let (member, workflow) = resolve(workspace, unit)?;
        // It took part, so it is a unit of this graph: that is what makes the
        // member count right, and what makes a background target used daily
        // record a run rather than drifting towards looking stale.
        graph.units.push(unit.clone());

        if !workflow.needs.is_empty() {
            match is_after {
                true => bail!(
                    "'{unit}' is used as an after action, but declares `needs: {:?}`.\n\n\
                     An after action runs once the rest of the run is over, whichever way it \
                     went, so there is nowhere for its own dependencies to run. Drop its \
                     `needs`, or make them part of the workflow that runs it.",
                    workflow.needs,
                ),
                false => bail!(
                    "'{unit}' is used as a background target, but declares `needs: {:?}`.\n\n\
                     A background target is started before the first wave and waits for \
                     nothing, so there is nowhere for its own dependencies to run. Either drop \
                     its `needs`, or make it a `needs:` of the workflow that wants it instead \
                     of a `background:`.",
                    workflow.needs,
                ),
            }
        }
        if workflow.steps.is_empty() {
            bail!("'{unit}' is used as {role}, but has no steps to run.");
        }

        let own: HashSet<&str> = workflow.steps.iter().map(|s| s.name.as_str()).collect();

        for step in &workflow.steps {
            let mut compiled = step.clone();
            compiled.name = node_id(unit, &step.name);
            compiled.cache_id = Some(format!("{}:{}:{}", unit.member, unit.workflow, step.name));
            compiled.wave_group = workflow.wave_grouping.clone();
            compiled.workspace = Some(member.name.clone());
            compiled.cwd = Some(member.rel.clone());
            // Started and never waited for. A step that exits on its own is
            // allowed — a one-shot warm-up is a reasonable thing to want running
            // alongside — it simply finishes early. An after action is the
            // opposite: it runs, and is waited for, last.
            compiled.background = !is_after;
            compiled.after = is_after;
            compiled.recover = false;
            compiled.on_error = None;
            compiled.retry = None;
            // Only edges to its own siblings survive; a recovery branch has no
            // meaning for something nothing is waiting on.
            compiled.needs = step
                .needs
                .iter()
                .filter(|dep| own.contains(dep.as_str()))
                .map(|dep| node_id(unit, dep))
                .collect();
            // An after action's first steps follow the graph's last ones.
            if is_after && compiled.needs.is_empty() {
                compiled.needs = sinks.clone();
            }

            compiled.requires = merge_unique(
                &member.meta.requires,
                &merge_unique(&workflow.requires, &step.requires),
            );
            let mut env = workspace.env.clone();
            env.extend(member.meta.env.clone());
            compiled.env = env;
            compiled.required_env = workflow.required_env.clone();
            // The workflow's `env` names variables rather than setting them:
            // their values come from the run's environment, which the `.env`
            // search (and so the elected profile) decides.
            compiled.declared_env = workflow.env.clone();
            compiled.env_files = Vec::new();
            for file in &workflow.env_file {
                let path = join_rel(&member.rel, file);
                if !compiled.env_files.contains(&path) {
                    compiled.env_files.push(path);
                }
            }
            compiled.tags =
                merge_unique(&member.meta.tags, &merge_unique(&workflow.tags, &step.tags));
            if compiled.owner.is_none() {
                compiled.owner = workflow.owner.clone().or_else(|| member.meta.owner.clone());
            }

            graph.steps.push(compiled);
        }

        // A background target's own `required_env` is the run's too: it has to
        // start, and it cannot start without them. So is an after action's.
        for var in &workflow.required_env {
            if !graph.required_env.contains(var) {
                graph.required_env.push(var.clone());
            }
        }
    }

    validate_flowchart(&graph.steps, &format!("workflow '{}'", graph.label()))?;
    Ok(graph)
}

/// A Bazel label written in a step's own `needs`, checked and made canonical.
fn step_label(
    workspace: &Workspace,
    member: &super::Member,
    unit: &UnitId,
    step: &str,
    dep: &str,
) -> Result<String> {
    let label = super::bazel::canonical(dep);
    if !workspace.build_backend.uses_bazel() {
        bail!(
            "Step '{step}' of workflow '{}' in sub-workspace '{}' needs the Bazel target '{dep}', \
             but the build backend is 'ciabatta'. Set `build_backend: mixed` (or `bazel`) in the \
             root .ciabatta/ciabatta.yaml to depend on Bazel targets.",
            unit.workflow,
            member.name
        );
    }
    if !workspace.bazel()?.has(&label) {
        bail!(
            "Step '{step}' of workflow '{}' in sub-workspace '{}' needs '{dep}', but Bazel has no \
             target {label}.",
            unit.workflow,
            member.name
        );
    }
    Ok(label)
}

/// The node a Bazel target named as a dependency becomes.
///
/// It builds the target and nothing else, from the directory of the
/// sub-workspace that owns it (Bazel takes an absolute label from anywhere in
/// its workspace). Bazel has its own cache, so ciabatta's is off for it — and
/// it says it writes nothing ciabatta tracks, so the steps behind it are
/// still keyed on their own inputs rather than rerun every time.
fn bazel_node(
    workspace: &Workspace,
    label: &str,
    owner: Option<&str>,
    needs: Vec<String>,
) -> RunStep {
    let member = owner.and_then(|name| workspace.member(name));
    let mut step = RunStep {
        name: label.to_string(),
        bazel: Some(label.to_string()),
        description: Some(format!("bazel build {label}")),
        needs,
        workspace: member.map(|m| m.name.clone()),
        cwd: member.map(|m| m.rel.clone()),
        owner: member.and_then(|m| m.meta.owner.clone()),
        cache: Some(crate::cache::CacheConfig {
            enabled: Some(false),
            no_outputs: Some(true),
            ..Default::default()
        }),
        ..Default::default()
    };
    step.fill_bazel_action();
    step
}

/// The workspaces a member's environment resolves through, outermost first.
///
/// The monorepo root, then every sub-workspace between it and this member, then
/// the member itself — the order a required variable is looked for in.
fn env_layers<'a>(
    workspace: &'a Workspace,
    member: &'a Member,
) -> Vec<crate::environment::files::Layer<'a>> {
    use crate::environment::files::Layer;

    let mut layers: Vec<Layer<'a>> = Vec::new();
    // The root is a level even when it's an umbrella — it isn't a package, but
    // its `.env` is still the outermost thing a step falls back to.
    if member.rel != "." {
        layers.push(Layer {
            dir: &workspace.root,
            meta: &workspace.root_meta,
        });
    }

    let mut between: Vec<&'a Member> = workspace
        .members
        .iter()
        .filter(|other| other.rel != "." && encloses(&other.rel, &member.rel))
        .collect();
    // Shallowest first, so the nearest enclosing workspace is layered last.
    between.sort_by_key(|other| other.rel.matches('/').count());
    for other in between {
        layers.push(Layer {
            dir: &other.dir,
            meta: &other.meta,
        });
    }

    layers.push(Layer {
        dir: &member.dir,
        meta: &member.meta,
    });

    layers
}

/// Whether `outer` is a workspace directory containing `inner` — a proper
/// ancestor, not the same directory and not a sibling with a shared prefix
/// (`packages/api` does not enclose `packages/api-docs`).
fn encloses(outer: &str, inner: &str) -> bool {
    inner.starts_with(&format!("{}/", outer.trim_end_matches('/')))
}

/// Concatenate two `&[String]` lists, keeping first-seen order and dropping
/// repeats — how requirements cascade without accumulating duplicates.
fn merge_unique(base: &[String], extra: &[String]) -> Vec<String> {
    let mut out: Vec<String> = base.to_vec();
    for value in extra {
        if !out.contains(value) {
            out.push(value.clone());
        }
    }
    out
}

/// Join a member-relative path onto the member's own path, normalizing the
/// root member's `.` so paths stay tidy.
fn join_rel(member_rel: &str, path: &str) -> String {
    if member_rel == "." || member_rel.is_empty() {
        path.to_string()
    } else {
        format!("{}/{}", member_rel.trim_end_matches('/'), path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::CIABATTA_DIR;
    use std::path::{Path, PathBuf};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ciab_graph_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn member(root: &Path, rel: &str, config: &str) -> PathBuf {
        let dir = root.join(rel);
        std::fs::create_dir_all(dir.join(CIABATTA_DIR)).unwrap();
        std::fs::write(dir.join(CIABATTA_DIR).join("ciabatta.toml"), config).unwrap();
        dir
    }

    fn workflow(member: &Path, name: &str, body: &str) {
        let dir = member.join(CIABATTA_DIR).join(super::super::WORKFLOWS_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{name}.toml")), body).unwrap();
    }

    /// Three packages where Bazel and the declarations disagree: `web`
    /// declares `proto`, Bazel says `web` uses `api`, `api` uses `proto`.
    fn bazel_trio(name: &str, backend: &str) -> Workspace {
        let root = scratch(name);
        member(
            &root,
            ".",
            &format!("build_backend = \"{backend}\"\n[workspace]\numbrella = true\n"),
        );
        for (rel, extra) in [
            ("api", ""),
            ("proto", ""),
            ("web", "depends_on = [\"proto\"]\n"),
        ] {
            let dir = member(
                &root,
                rel,
                &format!("[workspace]\nname = \"{rel}\"\n{extra}"),
            );
            workflow(
                &dir,
                "build",
                "[[steps]]\nname = \"compile\"\nrun = \"true\"\n",
            );
            workflow(
                &dir,
                "lint",
                "[[steps]]\nname = \"check\"\nrun = \"true\"\nneeds = []\n",
            );
        }
        let ws = Workspace::load(&root).unwrap();
        ws.assume_bazel_dependencies(
            [
                ("web".to_string(), vec!["api".to_string()]),
                ("api".to_string(), vec!["proto".to_string()]),
            ]
            .into(),
        );
        ws
    }

    fn needs_of(graph: &WorkflowGraph, step: &str) -> Vec<String> {
        graph
            .steps
            .iter()
            .find(|s| s.name == step)
            .map(|s| s.needs.clone())
            .unwrap_or_default()
    }

    #[test]
    fn under_bazel_the_edges_come_from_bazel_and_declarations_are_ignored() {
        let ws = bazel_trio("bazel_only", "bazel");
        assert_eq!(ws.build_backend, super::super::bazel::BuildBackend::Bazel);
        let graph = build(&ws, "build", &Selection::default()).unwrap();
        assert_eq!(needs_of(&graph, "web:compile"), ["api:compile"]);
        assert_eq!(needs_of(&graph, "api:compile"), ["proto:compile"]);
        assert!(needs_of(&graph, "proto:compile").is_empty());
        let web = ws.member("web").unwrap();
        assert_eq!(ws.effective_depends_on(web), ["api"]);
    }

    #[test]
    fn mixed_takes_bazel_and_the_declarations_together() {
        let ws = bazel_trio("bazel_mixed", "mixed");
        let graph = build(&ws, "build", &Selection::default()).unwrap();
        let mut web = needs_of(&graph, "web:compile");
        web.sort();
        assert_eq!(web, ["api:compile", "proto:compile"]);
        // Bazel's edges, like a bare `depends_on`, mean the same-named workflow.
        let lint = build(&ws, "lint", &Selection::default()).unwrap();
        let mut web = needs_of(&lint, "web:check");
        web.sort();
        assert_eq!(web, ["api:check", "proto:check"]);
    }

    /// A small Bazel graph to resolve labels against: `//api:server` uses
    /// `//proto:gen`, which uses a source file.
    const BAZEL_GRAPH: &str = r#"digraph g {
  "//api:server" -> "//proto:gen"
  "//proto:gen" -> "//proto:api.proto"
  "//proto:build" -> "//proto:api.proto"
  "//tools:lint"
}"#;

    fn labelled(name: &str, backend: &str, web_needs: &str) -> Workspace {
        let root = scratch(name);
        member(
            &root,
            ".",
            &format!("build_backend = \"{backend}\"\n[workspace]\numbrella = true\n"),
        );
        for rel in ["api", "proto"] {
            let dir = member(&root, rel, &format!("[workspace]\nname = \"{rel}\"\n"));
            workflow(
                &dir,
                "build",
                "[[steps]]\nname = \"compile\"\nrun = \"true\"\n",
            );
        }
        let web = member(&root, "web", "[workspace]\nname = \"web\"\n");
        workflow(
            &web,
            "build",
            &format!(
                "needs = {web_needs}\n[[steps]]\nname = \"compile\"\nrun = \"true\"\n\
                 [[steps]]\nname = \"image\"\nbazel = \"//tools:lint\"\nneeds = [\"compile\"]\n"
            ),
        );
        let ws = Workspace::load(&root).unwrap();
        ws.assume_bazel_graph(BAZEL_GRAPH);
        ws
    }

    fn step_named<'a>(graph: &'a WorkflowGraph, name: &str) -> &'a RunStep {
        graph
            .steps
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no step {name}"))
    }

    #[test]
    fn a_label_in_a_steps_own_needs_holds_back_that_step_alone() {
        let root = scratch("step_label");
        member(
            &root,
            ".",
            "build_backend = \"bazel\"\n[workspace]\numbrella = true\n",
        );
        let web = member(&root, "web", "[workspace]\nname = \"web\"\n");
        workflow(
            &web,
            "build",
            "[[steps]]\nname = \"compile\"\nrun = \"true\"\n\
             needs = [\"//proto:gen\", \"@m//:lib\"]\n\
             [[steps]]\nname = \"lint\"\nrun = \"true\"\n\
             [[steps]]\nname = \"all\"\nbazel = \"api/...\"\nneeds = [\"compile\"]\n",
        );
        let ws = Workspace::load(&root).unwrap();
        ws.assume_bazel_graph(BAZEL_GRAPH);
        let graph = build(&ws, "build", &Selection::default()).unwrap();
        let mut compile = needs_of(&graph, "web:compile");
        compile.sort();
        assert_eq!(compile, ["//proto:gen", "@m//:lib"]);
        assert!(needs_of(&graph, "web:lint").is_empty());
        assert!(step_named(&graph, "//proto:gen").bazel.is_some());
        // A pattern stays a pattern; a short form is read from the root.
        let all = step_named(&graph, "web:all");
        assert_eq!(all.bazel.as_deref(), Some("//api/..."));

        // A label Bazel doesn't know is a compile error, not a failed run.
        workflow(
            &web,
            "build",
            "[[steps]]\nname = \"compile\"\nrun = \"true\"\nneeds = [\"//proto:nope\"]\n",
        );
        let ws = Workspace::load(&root).unwrap();
        ws.assume_bazel_graph(BAZEL_GRAPH);
        let err = build(&ws, "build", &Selection::default()).unwrap_err();
        assert!(
            format!("{err:#}").contains("Bazel has no target //proto:nope"),
            "{err:#}"
        );
    }

    #[test]
    fn a_bazel_label_in_needs_becomes_a_node_of_its_own() {
        let ws = labelled(
            "bazel_label",
            "mixed",
            r#"["//api:server", "@@//proto:gen"]"#,
        );
        let graph = build(
            &ws,
            "build",
            &Selection {
                only: vec!["web".to_string()],
                ..Default::default()
            },
        )
        .unwrap();
        let server = step_named(&graph, "//api:server");
        assert_eq!(server.bazel.as_deref(), Some("//api:server"));
        assert_eq!(server.workspace.as_deref(), Some("api"));
        assert!(
            server
                .run
                .as_deref()
                .unwrap()
                .contains("build -- '//api:server'")
        );
        // Ordered by Bazel's own graph: the server needs the generator.
        assert_eq!(server.needs, ["//proto:gen"]);
        assert!(step_named(&graph, "//proto:gen").needs.is_empty());
        // The workflow waits for both, at its entry step.
        let mut entry = needs_of(&graph, "web:compile");
        entry.sort();
        assert_eq!(entry, ["//api:server", "//proto:gen"]);
        // A `bazel:` step gets the command it stands for, and keeps its mark.
        let image = step_named(&graph, "web:image");
        assert_eq!(image.bazel.as_deref(), Some("//tools:lint"));
        assert!(image.run.as_deref().unwrap().contains("'//tools:lint'"));
    }

    #[test]
    fn mixed_resolves_a_name_as_ciabatta_first_and_bazel_second() {
        // `proto:build` is a ciabatta workflow and a Bazel target: ciabatta's
        // wins. `proto:gen` is only a Bazel target. `tools:lint` too.
        let ws = labelled(
            "bazel_short",
            "mixed",
            r#"["proto:build", "proto:gen", "tools:lint"]"#,
        );
        let graph = build(
            &ws,
            "build",
            &Selection {
                only: vec!["web".to_string()],
                ..Default::default()
            },
        )
        .unwrap();
        let mut entry = needs_of(&graph, "web:compile");
        entry.sort();
        assert_eq!(entry, ["//proto:gen", "//tools:lint", "proto:compile"]);
        // Neither one: the error says both were tried.
        let ws = labelled("bazel_short_missing", "mixed", r#"["proto:nope"]"#);
        let err = format!(
            "{:#}",
            build(&ws, "build", &Selection::default()).unwrap_err()
        );
        assert!(err.contains("isn't a Bazel target either"), "{err}");
    }

    #[test]
    fn a_bazel_label_under_the_ciabatta_backend_says_how_to_turn_bazel_on() {
        let ws = labelled("bazel_off", "ciabatta", r#"["//api:server"]"#);
        let err = format!(
            "{:#}",
            build(&ws, "build", &Selection::default()).unwrap_err()
        );
        assert!(err.contains("build_backend: mixed"), "{err}");
        let ws = labelled("bazel_unknown", "bazel", r#"["//api:nope"]"#);
        let err = format!(
            "{:#}",
            build(&ws, "build", &Selection::default()).unwrap_err()
        );
        assert!(err.contains("Bazel has no target //api:nope"), "{err}");
    }

    #[test]
    fn the_default_backend_never_asks_bazel() {
        let ws = bazel_trio("bazel_default", "ciabatta");
        let graph = build(&ws, "build", &Selection::default()).unwrap();
        assert_eq!(needs_of(&graph, "web:compile"), ["proto:compile"]);
        assert!(needs_of(&graph, "api:compile").is_empty());
    }

    /// A → B: the motivating example. `api`'s build needs `proto`'s generated
    /// stubs, and says so in its own config.
    fn api_and_proto(name: &str) -> (PathBuf, Workspace) {
        let root = scratch(name);
        let api = member(
            &root,
            "packages/api",
            "[workspace]\nname = \"api\"\nowner = \"Ada\"\ndepends_on = [\"proto:generate\"]\n",
        );
        workflow(
            &api,
            "build",
            "[[steps]]\nname = \"compile\"\nrun = \"cargo build\"\n\
             [[steps]]\nname = \"package\"\nrun = \"tar czf app.tgz .\"\nneeds = [\"compile\"]\n",
        );
        let proto = member(&root, "packages/proto", "[workspace]\nname = \"proto\"\n");
        workflow(
            &proto,
            "generate",
            "[[steps]]\nname = \"protoc\"\nrun = \"protoc --rust_out=.\"\n",
        );
        let ws = Workspace::load(&root).unwrap();
        (root, ws)
    }

    /// A `background:` target is pulled into the graph but never ordered: it is
    /// named the way `needs` names things, and the only difference is that
    /// nothing waits for it.
    /// An `after:` target is compiled last, drawn in the waves after
    /// everything else, and marked so the engine runs it either way.
    #[test]
    fn an_after_target_follows_the_whole_graph() {
        let root = scratch("after");
        let db = member(&root, "packages/db", "[workspace]\nname = \"db\"\n");
        workflow(
            &db,
            "teardown",
            "[[steps]]\nname = \"drop\"\nrun = \"dropdb test\"\n\
             [[steps]]\nname = \"report\"\nrun = \"echo done\"\nneeds = [\"drop\"]\n",
        );
        let web = member(&root, "packages/web", "[workspace]\nname = \"web\"\n");
        workflow(
            &web,
            "test",
            "after = [\"db:teardown\"]\n\
             [[steps]]\nname = \"compile\"\nrun = \"yarn build\"\n\
             [[steps]]\nname = \"unit\"\nrun = \"yarn unit\"\nneeds = [\"compile\"]\n\
             [[steps]]\nname = \"lint\"\nrun = \"yarn lint\"\nneeds = [\"compile\"]\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let graph = build(&ws, "test", &Selection::default()).unwrap();

        let drop = graph.steps.iter().find(|s| s.name == "db:drop").unwrap();
        assert!(drop.after && !drop.background);
        // Its first step follows the graph's last ones; its second keeps its own edge.
        assert_eq!(drop.needs, ["web:unit", "web:lint"]);
        let report = graph.steps.iter().find(|s| s.name == "db:report").unwrap();
        assert_eq!(report.needs, ["db:drop"]);

        let waves: Vec<Vec<&str>> = graph
            .waves()
            .iter()
            .map(|w| w.iter().map(|s| s.name.as_str()).collect())
            .collect();
        assert_eq!(
            waves,
            vec![
                vec!["web:compile"],
                vec!["web:unit", "web:lint"],
                vec!["db:drop"],
                vec!["db:report"],
            ]
        );

        // Something the run already includes can't also be what runs after it.
        workflow(
            &web,
            "test",
            "after = [\"web:build\"]\nneeds = [\"web:build\"]\n\
             [[steps]]\nname = \"unit\"\nrun = \"yarn unit\"\n",
        );
        workflow(
            &web,
            "build",
            "[[steps]]\nname = \"compile\"\nrun = \"yarn build\"\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let err = build(&ws, "test", &Selection::default())
            .unwrap_err()
            .to_string();
        assert!(err.contains("both an after action"), "{err}");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_background_target_is_pulled_in_but_never_ordered() {
        let root = scratch("background");
        let mock = member(&root, "packages/mock", "[workspace]\nname = \"mock\"\n");
        workflow(
            &mock,
            "serve",
            "[[steps]]\nname = \"api\"\nrun = \"node mock.js\"\n",
        );
        let web = member(&root, "packages/web", "[workspace]\nname = \"web\"\n");
        workflow(
            &web,
            "test",
            "background = [\"mock:serve\"]\n\
             [[steps]]\nname = \"compile\"\nrun = \"yarn build\"\n\
             [[steps]]\nname = \"integration\"\nrun = \"yarn test\"\nneeds = [\"compile\"]\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let graph = build(&ws, "test", &Selection::default()).unwrap();

        let task = graph
            .steps
            .iter()
            .find(|s| s.name == "mock:api")
            .expect("the target's step is a node of the graph");
        assert!(task.background, "marked as a background task");
        assert!(task.needs.is_empty(), "and waits for nothing itself");

        // Nothing depends on it, so it can never gate anything.
        assert!(
            !graph
                .steps
                .iter()
                .any(|s| s.needs.iter().any(|n| n == "mock:api")),
            "nothing may declare a dependency on a background task"
        );

        // And it is in no wave: the waves are the ordinary two.
        let waves: Vec<Vec<&str>> = graph
            .waves()
            .iter()
            .map(|w| w.iter().map(|s| s.name.as_str()).collect())
            .collect();
        assert_eq!(waves, vec![vec!["web:compile"], vec!["web:integration"]]);

        let _ = std::fs::remove_dir_all(&root);
    }

    /// A background target's steps keep the order they declare among
    /// themselves — a database has to be up before the app that talks to it,
    /// and that is the referenced workflow's own business.
    #[test]
    fn a_background_targets_own_step_order_survives() {
        let root = scratch("backgroundorder");
        let stack = member(&root, "packages/stack", "[workspace]\nname = \"stack\"\n");
        workflow(
            &stack,
            "up",
            "[[steps]]\nname = \"db\"\nrun = \"postgres\"\n\
             [[steps]]\nname = \"app\"\nrun = \"node app.js\"\nneeds = [\"db\"]\n",
        );
        let web = member(&root, "packages/web", "[workspace]\nname = \"web\"\n");
        workflow(
            &web,
            "test",
            "background = [\"stack:up\"]\n\
             [[steps]]\nname = \"t\"\nrun = \"yarn test\"\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let graph = build(&ws, "test", &Selection::default()).unwrap();

        let app = graph.steps.iter().find(|s| s.name == "stack:app").unwrap();
        assert_eq!(
            app.needs,
            vec!["stack:db".to_string()],
            "its own ordering is kept; only edges to the graph proper are dropped"
        );
        assert!(app.background);

        let _ = std::fs::remove_dir_all(&root);
    }

    /// The mistakes worth catching where they are made.
    #[test]
    fn a_background_target_that_cannot_work_is_refused() {
        // Names something that doesn't exist.
        let root = scratch("badbg0");
        let web = member(&root, "packages/web", "[workspace]\nname = \"web\"\n");
        workflow(
            &web,
            "test",
            "background = [\"nope:serve\"]\n[[steps]]\nname = \"t\"\nrun = \"yarn test\"\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let err = build(&ws, "test", &Selection::default())
            .expect_err("a background target that doesn't exist is a typo")
            .to_string();
        assert!(err.contains("nope"), "names it: {err}");
        let _ = std::fs::remove_dir_all(&root);

        // A target that itself declares `needs` has nowhere to run them.
        let root = scratch("badbg1");
        let mock = member(&root, "packages/mock", "[workspace]\nname = \"mock\"\n");
        workflow(
            &mock,
            "serve",
            "needs = [\"proto:generate\"]\n[[steps]]\nname = \"api\"\nrun = \"node mock.js\"\n",
        );
        member(&root, "packages/proto", "[workspace]\nname = \"proto\"\n");
        workflow(
            &root.join("packages/proto"),
            "generate",
            "[[steps]]\nname = \"gen\"\nrun = \"protoc\"\n",
        );
        let web = member(&root, "packages/web", "[workspace]\nname = \"web\"\n");
        workflow(
            &web,
            "test",
            "background = [\"mock:serve\"]\n[[steps]]\nname = \"t\"\nrun = \"yarn test\"\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let err = build(&ws, "test", &Selection::default())
            .expect_err("a background target cannot wait for anything")
            .to_string();
        assert!(err.contains("needs"), "explains why: {err}");
        let _ = std::fs::remove_dir_all(&root);

        // The same unit reached both as a background target and as graph work.
        let root = scratch("badbg2");
        let mock = member(&root, "packages/mock", "[workspace]\nname = \"mock\"\n");
        workflow(
            &mock,
            "test",
            "[[steps]]\nname = \"api\"\nrun = \"node mock.js\"\n",
        );
        let web = member(&root, "packages/web", "[workspace]\nname = \"web\"\n");
        workflow(
            &web,
            "test",
            "background = [\"mock:test\"]\n[[steps]]\nname = \"t\"\nrun = \"yarn test\"\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let err = build(&ws, "test", &Selection::default())
            .expect_err("a unit cannot be both waited for and not waited for")
            .to_string();
        assert!(err.contains("both a background target"), "says so: {err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cross_workspace_dependency_is_pulled_in_and_ordered_first() {
        let (root, ws) = api_and_proto("cross");
        let graph = build(&ws, "build", &Selection::default()).unwrap();

        // The `proto` unit came along even though only `api` defines "build".
        assert_eq!(
            graph.units,
            vec![
                UnitId {
                    member: "proto".into(),
                    workflow: "generate".into()
                },
                UnitId {
                    member: "api".into(),
                    workflow: "build".into()
                },
            ]
        );

        let names: Vec<&str> = graph.steps.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["proto:protoc", "api:compile", "api:package"]);

        // api's entry step waits on proto's exit step; its own chain is intact.
        let compile = graph
            .steps
            .iter()
            .find(|s| s.name == "api:compile")
            .unwrap();
        assert_eq!(compile.needs, vec!["proto:protoc".to_string()]);
        let package = graph
            .steps
            .iter()
            .find(|s| s.name == "api:package")
            .unwrap();
        assert_eq!(package.needs, vec!["api:compile".to_string()]);

        // Every node knows where it came from and where to run.
        assert_eq!(compile.workspace.as_deref(), Some("api"));
        assert_eq!(compile.cwd.as_deref(), Some("packages/api"));
        assert_eq!(compile.owner.as_deref(), Some("Ada"));

        // Waves are the render order: proto first, then api's two steps.
        let waves = graph.waves();
        assert_eq!(waves.len(), 3);
        assert_eq!(waves[0][0].name, "proto:protoc");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn solo_runs_only_what_was_asked_for() {
        let (root, ws) = api_and_proto("solo");
        let graph = build(
            &ws,
            "build",
            &Selection {
                only: vec!["api".into()],
                solo: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(graph.units.len(), 1);
        let names: Vec<&str> = graph.steps.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["api:compile", "api:package"]);
        // With nothing upstream, the entry step waits on nothing.
        assert!(graph.steps[0].needs.is_empty());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn bare_member_dependency_means_the_same_workflow_and_tolerates_absence() {
        let root = scratch("bare");
        let api = member(
            &root,
            "api",
            "[workspace]\nname = \"api\"\ndepends_on = [\"common\"]\n",
        );
        workflow(&api, "build", "[[steps]]\nname = \"b\"\nrun = \"true\"\n");
        workflow(&api, "lint", "[[steps]]\nname = \"l\"\nrun = \"true\"\n");
        let common = member(&root, "common", "[workspace]\nname = \"common\"\n");
        workflow(
            &common,
            "build",
            "[[steps]]\nname = \"c\"\nrun = \"true\"\n",
        );
        let ws = Workspace::load(&root).unwrap();

        // "build" exists in both, so the dependency applies.
        let build_graph = build(&ws, "build", &Selection::default()).unwrap();
        let api_b = build_graph
            .steps
            .iter()
            .find(|s| s.name == "api:b")
            .unwrap();
        assert_eq!(api_b.needs, vec!["common:c".to_string()]);

        // "lint" doesn't exist in common, so the dependency simply doesn't apply.
        let lint_graph = build(&ws, "lint", &Selection::default()).unwrap();
        assert_eq!(lint_graph.units.len(), 1);
        assert!(lint_graph.steps[0].needs.is_empty());

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn two_workflows_compile_into_one_graph_with_shared_dependencies_run_once() {
        let root = scratch("multi");
        let api = member(
            &root,
            "api",
            "[workspace]\nname = \"api\"\ndepends_on = [\"proto:generate\"]\n",
        );
        workflow(
            &api,
            "build",
            "[[steps]]\nname = \"compile\"\nrun = \"true\"\n",
        );
        workflow(&api, "test", "[[steps]]\nname = \"unit\"\nrun = \"true\"\n");
        let proto = member(&root, "proto", "[workspace]\nname = \"proto\"\n");
        workflow(
            &proto,
            "generate",
            "[[steps]]\nname = \"protoc\"\nrun = \"true\"\n",
        );
        let ws = Workspace::load(&root).unwrap();

        let graph = build_many(
            &ws,
            &["build".to_string(), "test".to_string()],
            &Selection::default(),
        )
        .unwrap();

        // proto:generate is a dependency of both api workflows, and appears once.
        let names: Vec<&str> = graph.steps.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names.iter().filter(|n| n.contains("protoc")).count(), 1);
        assert_eq!(graph.units.len(), 3);
        assert_eq!(graph.label(), "build + test");

        // api contributes two units now, so its nodes carry the workflow name.
        assert!(names.contains(&"api:build:compile"));
        assert!(names.contains(&"api:test:unit"));

        // Both api workflows still wait on the shared dependency.
        for name in ["api:build:compile", "api:test:unit"] {
            let step = graph.steps.iter().find(|s| s.name == name).unwrap();
            assert_eq!(step.needs, vec!["proto:protoc".to_string()], "{name}");
        }

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_monorepo_roots_standard_variables_reach_every_step() {
        let root = scratch("rootenv");
        member(
            &root,
            ".",
            "[workspace]\numbrella = true\n\n[workspace.env]\n\
             LOG_LEVEL = \"info\"\nREGION = \"us-east-1\"\n",
        );
        let api = member(
            &root,
            "api",
            "[workspace]\nname = \"api\"\n\n[workspace.env]\nREGION = \"eu-west-1\"\n",
        );
        workflow(&api, "build", "[[steps]]\nname = \"b\"\nrun = \"true\"\n");
        let ws = Workspace::load(&root).unwrap();
        let graph = build(&ws, "build", &Selection::default()).unwrap();
        let step = &graph.steps[0];

        // The umbrella's variables are inherited…
        assert_eq!(step.env.get("LOG_LEVEL").unwrap(), "info");
        // …but a package may still override one for itself.
        assert_eq!(step.env.get("REGION").unwrap(), "eu-west-1");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn tags_accumulate_from_workspace_through_workflow_to_step() {
        let root = scratch("tags");
        let api = member(
            &root,
            "api",
            "[workspace]\nname = \"api\"\ntags = [\"backend\"]\n",
        );
        workflow(
            &api,
            "test",
            "tags = [\"slow\"]\n[[steps]]\nname = \"unit\"\nrun = \"true\"\ntags = [\"fast\"]\n\
             [[steps]]\nname = \"e2e\"\nrun = \"true\"\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let graph = build(&ws, "test", &Selection::default()).unwrap();

        // Unlike env, tags accumulate rather than override.
        let unit = graph.steps.iter().find(|s| s.name == "api:unit").unwrap();
        assert_eq!(unit.tags, vec!["backend", "slow", "fast"]);
        // A step with no tags of its own still inherits both outer levels.
        let e2e = graph.steps.iter().find(|s| s.name == "api:e2e").unwrap();
        assert_eq!(e2e.tags, vec!["backend", "slow"]);

        // …which is what makes filtering the compiled graph work.
        let filters = crate::run::filter::parse_all(&["tag:fast".to_string()]).unwrap();
        let (kept, _) = crate::run::filter::apply(&graph.steps, &filters).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].name, "api:unit");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn requirements_and_env_cascade_from_workspace_to_step() {
        let root = scratch("cascade");
        let api = member(
            &root,
            "api",
            "[workspace]\nname = \"api\"\nrequires = [\"cargo\"]\n\n\
             [workspace.env]\nRUST_LOG = \"info\"\nSHARED = \"from-workspace\"\n",
        );
        workflow(
            &api,
            "build",
            "requires = [\"protoc\"]\nenv = [\"SHARED\", \"API_URL\"]\n\
             [[steps]]\nname = \"compile\"\nrun = \"cargo build\"\nrequires = [\"cargo\", \"sccache\"]\n\
             ",
        );
        let ws = Workspace::load(&root).unwrap();
        let graph = build(&ws, "build", &Selection::default()).unwrap();
        let step = &graph.steps[0];

        // Cascaded in order, de-duplicated (cargo appears once).
        assert_eq!(step.requires, vec!["cargo", "protoc", "sccache"]);
        assert_eq!(step.env.get("RUST_LOG").unwrap(), "info");
        // A workflow's `env` names variables without setting them, so the
        // value written at the workspace level is the one that stands.
        assert_eq!(step.env.get("SHARED").unwrap(), "from-workspace");
        assert_eq!(step.declared_env, vec!["SHARED", "API_URL"]);

        std::fs::remove_dir_all(&root).ok();
    }

    /// `env` used to be a map of values. Taking the names and dropping the
    /// values would quietly change what a build runs with, so the old shape is
    /// refused with the new one spelled out.
    #[test]
    fn a_workflow_env_map_is_refused_with_the_list_it_should_be() {
        let root = scratch("envmap");
        let api = member(&root, "api", "[workspace]\nname = \"api\"\n");
        workflow(
            &api,
            "build",
            "[env]\nMODE = \"release\"\n[[steps]]\nname = \"compile\"\nrun = \"make\"\n",
        );
        let err = format!("{:#}", Workspace::load(&root).unwrap_err());
        assert!(err.contains("env: [MODE]"), "{err}");
        assert!(err.contains(".env"), "{err}");

        std::fs::remove_dir_all(&root).ok();
    }

    /// A step can't set values either — removed in 0.6.4 along with the
    /// workflow-level map. The error carries the `.env` lines and the `env:`
    /// list to write instead.
    #[test]
    fn a_step_env_table_is_refused_with_where_its_values_go() {
        let root = scratch("stepenv");
        let api = member(&root, "api", "[workspace]\nname = \"api\"\n");
        workflow(
            &api,
            "build",
            "[[steps]]\nname = \"compile\"\nrun = \"make\"\n[steps.env]\nPROFILE = \"release\"\n",
        );
        let err = format!("{:#}", Workspace::load(&root).unwrap_err());
        assert!(err.contains("PROFILE=release"), "{err}");
        assert!(err.contains("env: [PROFILE]"), "{err}");

        std::fs::remove_dir_all(&root).ok();
    }

    /// The same target compiled into two workflows' graphs keeps one cache
    /// name. Its node id is shortened when its member contributes a single
    /// workflow — `proto:gen` alone, `proto:generate:gen` beside another of
    /// proto's workflows — and the cache keyed on that id, so each workflow
    /// rebuilt what the other had just built.
    #[test]
    fn a_shared_target_keeps_its_cache_name_across_workflows() {
        let root = scratch("sharedcache");
        let proto = member(&root, "proto", "[workspace]\nname = \"proto\"\n");
        workflow(
            &proto,
            "generate",
            "[[steps]]\nname = \"gen\"\nrun = \"protoc\"\n",
        );
        workflow(
            &proto,
            "lint",
            "needs = [\"proto:generate\"]\n[[steps]]\nname = \"check\"\nrun = \"buf lint\"\n",
        );
        let api = member(&root, "api", "[workspace]\nname = \"api\"\n");
        workflow(
            &api,
            "build",
            "needs = [\"proto:generate\"]\n[[steps]]\nname = \"compile\"\nrun = \"cargo build\"\n",
        );
        let ws = Workspace::load(&root).unwrap();

        let cache_name = |graph: &WorkflowGraph| {
            let step = graph
                .steps
                .iter()
                .find(|s| s.cache_name().ends_with(":gen"))
                .expect("the shared target is in the graph");
            (step.name.clone(), step.cache_name().to_string())
        };
        let (build_node, build_cache) =
            cache_name(&build(&ws, "build", &Selection::default()).unwrap());
        let (lint_node, lint_cache) =
            cache_name(&build(&ws, "lint", &Selection::default()).unwrap());

        // The graphs name it differently...
        assert_ne!(build_node, lint_node);
        // ...but the cache doesn't.
        assert_eq!(build_cache, "proto:generate:gen");
        assert_eq!(lint_cache, build_cache);

        std::fs::remove_dir_all(&root).ok();
    }

    /// A member's `.env` belongs to that member's steps. Pouring every
    /// member's file into one run-wide list is how one package's settings end
    /// up being read by another's steps.
    #[test]
    fn env_files_ride_on_the_steps_that_resolve_through_them() {
        let root = scratch("envfiles");
        let api = member(
            &root,
            "packages/api",
            "[workspace]\nname = \"api\"\nenv_file = \".env\"\n\
             env_default = \".env.default\"\n",
        );
        workflow(
            &api,
            "build",
            "env_file = [\".env.build\"]\nREQUIRED_ENV = [\"API_TOKEN\"]\n\
             [[steps]]\nname = \"b\"\nrun = \"true\"\n",
        );
        // The declared template has to exist and name the variable: declaring a
        // template that doesn't say what the variable is documents nothing, and
        // the chain check reads it rather than taking the declaration on trust.
        std::fs::write(api.join(".env.default"), "API_TOKEN=placeholder\n").unwrap();
        let ws = Workspace::load(&root).unwrap();
        let graph = build(&ws, "build", &Selection::default()).unwrap();
        assert!(
            graph.env_files.is_empty(),
            "a member's env files are its steps' business, not the whole run's"
        );
        assert_eq!(
            graph.steps[0].env_files,
            vec!["packages/api/.env.build"],
            "only the workflow's own files, rebased onto the monorepo root — \
             the workspace's `.env` is searched once, for the whole run"
        );
        assert_eq!(graph.required_env, vec!["API_TOKEN".to_string()]);
        std::fs::remove_dir_all(&root).ok();
    }

    fn levels_from(root: &Path, start: &Path) -> Vec<crate::run::EnvLevel> {
        crate::run::with_env_levels(
            crate::run::ResolvedRun::default(),
            root,
            start,
            &Default::default(),
        )
        .env_levels
    }

    /// The search runs from the workspace the run started in up to the root:
    /// a sibling's `.env` is never on it, and a run from the root reads only
    /// the root's.
    #[test]
    fn the_env_search_runs_from_where_the_run_started_up_to_the_root() {
        let root = scratch("chain");
        std::fs::create_dir_all(root.join(CIABATTA_DIR)).unwrap();
        std::fs::write(
            root.join(CIABATTA_DIR).join("ciabatta.toml"),
            "[workspace]\nname = \"repo\"\numbrella = true\n",
        )
        .unwrap();
        std::fs::write(root.join(".env.default"), "A=1\n").unwrap();

        let api = member(&root, "packages/api", "[workspace]\nname = \"api\"\n");
        member(&root, "packages/web", "[workspace]\nname = \"web\"\n");
        std::fs::create_dir_all(api.join("src")).unwrap();

        let files = |levels: Vec<crate::run::EnvLevel>| -> Vec<Vec<String>> {
            levels.into_iter().map(|l| l.files).collect()
        };
        assert_eq!(
            files(levels_from(&root, &api.join("src"))),
            [vec!["packages/api/.env"], vec![".env"]],
            "from a directory inside a package: that package, then the root"
        );
        assert_eq!(files(levels_from(&root, &root)), [vec![".env"]]);
        assert_eq!(
            levels_from(&root, &root)[0].default.as_deref(),
            Some(".env.default")
        );

        std::fs::remove_dir_all(&root).ok();
    }

    /// A workspace nested inside another is a level of its own: the search
    /// picks up every enclosing workspace, nearest first, and only those.
    #[test]
    fn the_env_search_picks_up_every_enclosing_workspace() {
        let root = scratch("nested");
        std::fs::create_dir_all(root.join(CIABATTA_DIR)).unwrap();
        std::fs::write(
            root.join(CIABATTA_DIR).join("ciabatta.toml"),
            "[workspace]\nname = \"repo\"\numbrella = true\n",
        )
        .unwrap();
        member(&root, "services", "[workspace]\nname = \"services\"\n");
        let api = member(
            &root,
            "services/api",
            "[workspace]\nname = \"api\"\nenv_file = [\".env\", \".env.local\"]\n",
        );
        // A near-miss on the path prefix: `services-legacy` encloses nothing.
        member(&root, "services-legacy", "[workspace]\nname = \"legacy\"\n");

        let levels: Vec<Vec<String>> = levels_from(&root, &api)
            .into_iter()
            .map(|l| l.files)
            .collect();
        assert_eq!(
            levels,
            [
                vec!["services/api/.env", "services/api/.env.local"],
                vec!["services/.env"],
                vec![".env"],
            ],
            "nearest first, and `services-legacy` is a sibling, not a parent"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    /// A workflow that can't run without certain variables has to say where
    /// they're documented — and it's the *sub-workspace* that declared them
    /// that has to say so, not the monorepo root, which never mentioned them.
    #[test]
    fn a_member_needing_variables_must_name_its_template() {
        let root = scratch("envdefault");
        let api = member(&root, "packages/api", "[workspace]\nname = \"api\"\n");
        workflow(
            &api,
            "build",
            "REQUIRED_ENV = [\"API_TOKEN\"]\n\
             [[steps]]\nname = \"b\"\nrun = \"true\"\n",
        );

        let ws = Workspace::load(&root).unwrap();
        let err = build(&ws, "build", &Selection::default())
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("packages/api/.env (just 'api')"),
            "the error must name the member's .env: {err}"
        );
        assert!(err.contains("API_TOKEN"), "and the variables: {err}");
        assert!(
            err.contains("ciabatta build ... --api-token=…"),
            "and how to pass them as arguments: {err}"
        );
        assert!(
            err.contains("ciabatta build -e API_TOKEN=…"),
            "or with -e: {err}"
        );
        assert!(err.contains("env_default"), "and the fix: {err}");

        // A member with no required_env is asked for nothing.
        let web = member(&root, "packages/web", "[workspace]\nname = \"web\"\n");
        workflow(&web, "bundle", "[[steps]]\nname = \"b\"\nrun = \"true\"\n");
        let ws = Workspace::load(&root).unwrap();
        assert!(build(&ws, "bundle", &Selection::default()).is_ok());

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn node_ids_disambiguate_when_one_member_contributes_twice() {
        let root = scratch("twounits");
        let api = member(&root, "api", "[workspace]\nname = \"api\"\n");
        // Workflow-level `needs`, so only `build` waits on `codegen` — a
        // blanket depends_on would make codegen depend on itself.
        workflow(
            &api,
            "build",
            "needs = [\"self:codegen\"]\n[[steps]]\nname = \"compile\"\nrun = \"true\"\n",
        );
        workflow(
            &api,
            "codegen",
            "[[steps]]\nname = \"gen\"\nrun = \"true\"\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let graph = build(&ws, "build", &Selection::default()).unwrap();

        let names: Vec<&str> = graph.steps.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["api:codegen:gen", "api:build:compile"]);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_dependency_cycle_names_the_loop() {
        let root = scratch("cycle");
        let a = member(
            &root,
            "a",
            "[workspace]\nname = \"a\"\ndepends_on = [\"b\"]\n",
        );
        workflow(&a, "build", "[[steps]]\nname = \"s\"\nrun = \"true\"\n");
        let b = member(
            &root,
            "b",
            "[workspace]\nname = \"b\"\ndepends_on = [\"a\"]\n",
        );
        workflow(&b, "build", "[[steps]]\nname = \"s\"\nrun = \"true\"\n");
        let ws = Workspace::load(&root).unwrap();

        let err = build(&ws, "build", &Selection::default())
            .unwrap_err()
            .to_string();
        assert!(err.contains("cycle"), "{err}");
        assert!(err.contains("a:build") && err.contains("b:build"), "{err}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_dependency_on_an_unknown_sub_workspace_is_reported() {
        let root = scratch("unknown");
        let a = member(
            &root,
            "a",
            "[workspace]\nname = \"a\"\ndepends_on = [\"ghost:build\"]\n",
        );
        workflow(&a, "build", "[[steps]]\nname = \"s\"\nrun = \"true\"\n");
        let ws = Workspace::load(&root).unwrap();
        let err = build(&ws, "build", &Selection::default())
            .unwrap_err()
            .to_string();
        assert!(err.contains("no sub-workspace is named 'ghost'"), "{err}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_missing_workflow_lists_what_does_exist() {
        let root = scratch("nowf");
        let a = member(&root, "a", "[workspace]\nname = \"a\"\n");
        workflow(&a, "build", "[[steps]]\nname = \"s\"\nrun = \"true\"\n");
        let ws = Workspace::load(&root).unwrap();
        let err = build(&ws, "deploy", &Selection::default())
            .unwrap_err()
            .to_string();
        assert!(err.contains("Available workflows: build"), "{err}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_read_only_view_compiles_past_unset_required_env() {
        let root = scratch("viewenv");
        let a = member(&root, "a", "[workspace]\nname = \"a\"\n");
        workflow(
            &a,
            "bootstrap",
            "required_env = [\"CIAB_TEST_NEVER_SET_SECRET\"]\n[[steps]]\nname = \"s\"\nrun = \"true\"\n",
        );
        let ws = Workspace::load(&root).unwrap();
        // A run refuses to compile without it...
        let err = build(&ws, "bootstrap", &Selection::default()).unwrap_err();
        assert!(
            format!("{err}").contains("CIAB_TEST_NEVER_SET_SECRET"),
            "{err}"
        );
        // ...but the cache page and the graph view still get the graph.
        let view = Selection {
            skip_env_check: true,
            ..Default::default()
        };
        let graph = build(&ws, "bootstrap", &view).unwrap();
        assert_eq!(graph.steps.len(), 1);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_step_needing_a_non_step_says_which_workflow_it_is_in() {
        let root = scratch("badneed");
        let a = member(&root, "a", "[workspace]\nname = \"a\"\n");
        workflow(
            &a,
            "build",
            "[[steps]]\nname = \"s\"\nrun = \"true\"\nneeds = [\"other:thing\"]\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let err = build(&ws, "build", &Selection::default())
            .unwrap_err()
            .to_string();
        assert!(err.contains("not a step in that workflow"), "{err}");
        assert!(err.contains("depends_on"), "{err}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// `inputs_from` reads an earlier step's outputs as inputs, by whichever of
    /// its names is unambiguous, and refuses a step that doesn't run first.
    #[test]
    fn inputs_from_resolves_to_the_named_steps_outputs() {
        let root = scratch("inputsfrom");
        let proto = member(&root, "proto", "[workspace]\nname = \"proto\"\n");
        workflow(
            &proto,
            "build",
            "[cache]\nenabled = true\ninputs = [\"proto/src\"]\noutputs = [\"proto/gen\"]\n\
             [[steps]]\nname = \"generate\"\nrun = \"make\"\n",
        );
        let api = member(
            &root,
            "api",
            "[workspace]\nname = \"api\"\ndepends_on = [\"proto:build\"]\n",
        );
        for reference in ["proto:build:generate", "proto:generate", "generate"] {
            workflow(
                &api,
                "build",
                &format!(
                    "[cache]\nenabled = true\ninputs = [\"api/src\"]\n\
                     inputs_from = [\"{reference}\"]\n\
                     [[steps]]\nname = \"compile\"\nrun = \"make\"\n"
                ),
            );
            let ws = Workspace::load(&root).unwrap();
            let graph = build(&ws, "build", &Selection::default()).unwrap();
            let compile = graph
                .steps
                .iter()
                .find(|s| s.name == "api:compile")
                .unwrap();
            let cache = compile.cache.as_ref().unwrap();
            assert_eq!(cache.upstream_outputs, ["proto/gen"], "{reference}");
            assert_eq!(cache.inputs, ["api/src"], "its own inputs stay as written");
        }

        // And they are read, though they sit in another sub-workspace — whose
        // files are otherwise kept out of this one's inputs.
        std::fs::create_dir_all(root.join("proto/gen")).unwrap();
        std::fs::write(root.join("proto/gen/out.rs"), "// generated").unwrap();
        std::fs::write(root.join("proto/notes.txt"), "not an output").unwrap();
        let ws = Workspace::load(&root).unwrap();
        let graph = build(&ws, "build", &Selection::default()).unwrap();
        let compile = graph
            .steps
            .iter()
            .find(|s| s.name == "api:compile")
            .unwrap();
        let read: Vec<String> = compile
            .cache
            .clone()
            .unwrap()
            .list_inputs(&root, Some("api"))
            .unwrap()
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert_eq!(read, ["proto/gen/out.rs"], "{read:?}");

        // The other way round: proto doesn't run after api.
        workflow(
            &proto,
            "build",
            "[cache]\nenabled = true\ninputs = [\"proto/src\"]\noutputs = [\"proto/gen\"]\n\
             inputs_from = [\"api:build:compile\"]\n\
             [[steps]]\nname = \"generate\"\nrun = \"make\"\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let err = build(&ws, "build", &Selection::default())
            .unwrap_err()
            .to_string();
        assert!(err.contains("doesn't run after it"), "{err}");

        // A name that isn't in the graph.
        workflow(
            &proto,
            "build",
            "[cache]\nenabled = true\ninputs = [\"x\"]\ninputs_from = [\"nope\"]\n\
             [[steps]]\nname = \"generate\"\nrun = \"make\"\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let err = build(&ws, "build", &Selection::default())
            .unwrap_err()
            .to_string();
        assert!(err.contains("names no step"), "{err}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// What a build reads is a property of that build, so it is declared on the
    /// workflow — and has to reach every step of it without each step repeating
    /// the list.
    #[test]
    fn a_workflows_cache_settings_reach_its_steps() {
        let root = scratch("wfcache");
        let a = member(&root, "a", "[workspace]\nname = \"a\"\n");
        workflow(
            &a,
            "build",
            "[cache]\nenabled = true\ninputs = [\"src/**/*\"]\noutputs = [\"dist/**/*\"]\n\
             [[steps]]\nname = \"compile\"\nrun = \"make\"\n\
             [[steps]]\nname = \"docs\"\nrun = \"make docs\"\n\
             [steps.cache]\ninputs = [\"docs/**/*\"]\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let graph = build(&ws, "build", &Selection::default()).unwrap();

        let compile = graph.steps.iter().find(|s| s.name == "a:compile").unwrap();
        let cache = compile.cache.as_ref().expect("inherited from the workflow");
        assert_eq!(cache.enabled, Some(true));
        assert_eq!(cache.inputs, vec!["src/**/*".to_string()]);
        assert_eq!(cache.outputs, vec!["dist/**/*".to_string()]);

        // A step that narrows one field keeps the rest, and does not silently
        // turn caching off by failing to mention `enabled`.
        let docs = graph.steps.iter().find(|s| s.name == "a:docs").unwrap();
        let cache = docs.cache.as_ref().expect("its own, over the workflow's");
        assert_eq!(cache.inputs, vec!["docs/**/*".to_string()], "stated wins");
        assert_eq!(
            cache.outputs,
            vec!["dist/**/*".to_string()],
            "and the rest is inherited"
        );
        assert_eq!(cache.enabled, Some(true));

        std::fs::remove_dir_all(&root).ok();
    }

    /// Push and pull are the same artifact in opposite directions. `from:` says
    /// so once, rather than leaving two copies to drift apart.
    #[test]
    fn a_pull_step_inherits_the_push_step_it_mirrors() {
        let root = scratch("from");
        let a = member(&root, "a", "[workspace]\nname = \"a\"\n");
        workflow(
            &a,
            "release",
            "[[steps]]\nname = \"publish\"\nkind = \"push\"\n\
             registry = \"nexus\"\nartifact = \"dist/app\"\n\
             publish_path = \"app/{CIABATTA_COMMIT}/app\"\n\
             [[steps]]\nname = \"fetch\"\nkind = \"pull\"\nfrom = \"publish\"\n\
             [[steps]]\nname = \"fetch-elsewhere\"\nkind = \"pull\"\nfrom = \"publish\"\n\
             artifact = \"vendor/app\"\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let graph = build(&ws, "release", &Selection::default()).unwrap();
        let run = into_run(graph).unwrap();

        let fetch = run.steps.iter().find(|s| s.name == "a:fetch").unwrap();
        let transfer = fetch.transfer().expect("a pull step has a transfer");
        assert_eq!(transfer.direction, crate::run::Direction::Pull);
        assert_eq!(transfer.registry, Some("nexus"));
        assert_eq!(transfer.artifact, Some("dist/app"));

        // What the step states for itself wins over what it inherits.
        let elsewhere = run
            .steps
            .iter()
            .find(|s| s.name == "a:fetch-elsewhere")
            .unwrap();
        let transfer = elsewhere.transfer().unwrap();
        assert_eq!(transfer.registry, Some("nexus"), "inherited");
        assert_eq!(transfer.artifact, Some("vendor/app"), "stated wins");

        std::fs::remove_dir_all(&root).ok();
    }

    /// The usual reason to pull: fetching what another workflow published,
    /// without that workflow being part of this run.
    #[test]
    fn a_from_can_name_a_push_in_a_workflow_outside_the_graph() {
        let root = scratch("from_outside");
        let a = member(&root, "a", "[workspace]\nname = \"a\"\n");
        let b = member(&root, "b", "[workspace]\nname = \"b\"\n");
        workflow(
            &a,
            "release",
            "[[steps]]\nname = \"publish\"\nkind = \"push\"\nregistry = \"nexus\"\n\
             artifact = \"dist/app\"\npublish_path = \"app/1\"\n",
        );
        workflow(
            &a,
            "fetch",
            "[[steps]]\nname = \"get\"\nkind = \"pull\"\nfrom = \"release:publish\"\n",
        );
        workflow(
            &b,
            "fetch",
            "[[steps]]\nname = \"get\"\nkind = \"pull\"\nfrom = \"a:release:publish\"\n\
             artifact = \"vendor/app\"\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let run = into_run(build(&ws, "fetch", &Selection::default()).unwrap()).unwrap();

        assert!(run.steps.iter().all(|s| !s.name.contains("publish")));
        let own = run.steps.iter().find(|s| s.name == "a:get").unwrap();
        let transfer = own.transfer().unwrap();
        assert_eq!(transfer.registry, Some("nexus"));
        assert_eq!(transfer.artifact, Some("dist/app"));

        let other = run.steps.iter().find(|s| s.name == "b:get").unwrap();
        let transfer = other.transfer().unwrap();
        assert_eq!(transfer.registry, Some("nexus"));
        assert_eq!(transfer.artifact, Some("vendor/app"), "stated wins");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_from_that_names_nothing_is_refused_with_the_options_listed() {
        let root = scratch("from_missing");
        let a = member(&root, "a", "[workspace]\nname = \"a\"\n");
        workflow(
            &a,
            "release",
            "[[steps]]\nname = \"publish\"\nkind = \"push\"\nregistry = \"nexus\"\n\
             [[steps]]\nname = \"fetch\"\nkind = \"pull\"\nfrom = \"nope\"\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let graph = build(&ws, "release", &Selection::default()).unwrap();
        let err = into_run(graph).unwrap_err().to_string();
        assert!(err.contains("names no step"), "{err}");
        assert!(
            err.contains("a:publish"),
            "the error must list what is available: {err}"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn push_steps_and_recovery_nodes_survive_compilation() {
        let root = scratch("push");
        let a = member(&root, "a", "[workspace]\nname = \"a\"\n");
        workflow(
            &a,
            "release",
            "[[steps]]\nname = \"build\"\nrun = \"cargo build\"\non_error = \"fix\"\n\
             [[steps]]\nname = \"publish\"\nkind = \"push\"\nneeds = [\"build\"]\n\
             registry = \"nexus\"\nartifact = \"target/release/app\"\n\
             publish_path = \"app/bin\"\n\
             [[steps]]\nname = \"fix\"\nrecover = true\nretry = \"build\"\n\
             options = [ { label = \"clean\", run = \"cargo clean\", default = true } ]\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let graph = build(&ws, "release", &Selection::default()).unwrap();

        let publish = graph.steps.iter().find(|s| s.name == "a:publish").unwrap();
        assert!(publish.is_push());
        // A transfer step counts as having an action: the engine performs the
        // built-in move rather than running a command.
        assert!(publish.has_action());
        let transfer = publish.transfer().expect("a push step has a transfer");
        assert_eq!(transfer.registry, Some("nexus"));
        assert_eq!(transfer.artifact, Some("target/release/app"));

        // Recovery edges were renamed alongside everything else.
        let build_step = graph.steps.iter().find(|s| s.name == "a:build").unwrap();
        assert_eq!(build_step.on_error.as_deref(), Some("a:fix"));
        let fix = graph.steps.iter().find(|s| s.name == "a:fix").unwrap();
        assert_eq!(fix.retry.as_deref(), Some("a:build"));
        // A recovery node is not a wave of its own.
        assert!(graph.waves().iter().flatten().all(|s| s.name != "a:fix"));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn an_empty_workflow_is_refused() {
        let root = scratch("empty");
        let a = member(&root, "a", "[workspace]\nname = \"a\"\n");
        workflow(&a, "build", "description = \"nothing yet\"\n");
        let ws = Workspace::load(&root).unwrap();
        let err = build(&ws, "build", &Selection::default())
            .unwrap_err()
            .to_string();
        assert!(err.contains("has no steps"), "{err}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// Workflows sharing a `wave_grouping` start in the same wave — the later
    /// one's — and what follows them moves along, never ahead of its needs.
    #[test]
    fn a_wave_grouping_lines_workflows_up_without_breaking_needs() {
        let root = scratch("wavegroup");
        let proto = member(&root, "packages/proto", "[workspace]\nname = \"proto\"\n");
        workflow(
            &proto,
            "build",
            "[[steps]]\nname = \"gen\"\nrun = \"true\"\n",
        );
        workflow(
            &proto,
            "lint",
            "wave_grouping = \"lint\"\n[[steps]]\nname = \"check\"\nrun = \"true\"\n",
        );
        let api = member(
            &root,
            "packages/api",
            "[workspace]\nname = \"api\"\ndepends_on = [\"proto:build\"]\n",
        );
        workflow(
            &api,
            "build",
            "[[steps]]\nname = \"compile\"\nrun = \"true\"\n",
        );
        workflow(
            &api,
            "lint",
            "wave_grouping = \"lint\"\nneeds = [\"self:build\"]\n\
             [[steps]]\nname = \"check\"\nrun = \"true\"\n\
             [[steps]]\nname = \"report\"\nrun = \"true\"\nneeds = [\"check\"]\n",
        );
        let ws = Workspace::load(&root).unwrap();
        let graph = build_many(&ws, &["lint".to_string()], &Selection::default()).unwrap();
        let waves: Vec<Vec<String>> = graph
            .waves()
            .iter()
            .map(|wave| wave.iter().map(|s| s.name.clone()).collect())
            .collect();
        let wave_of = |needle: &str| {
            waves
                .iter()
                .position(|wave| wave.iter().any(|name| name.contains(needle)))
                .unwrap_or_else(|| panic!("{needle} in {waves:?}"))
        };
        // proto's lint would be wave 1 on its own; grouped, it waits for api's.
        assert_eq!(wave_of("proto:lint"), wave_of("api:lint"), "{waves:?}");
        assert!(wave_of("api:build") < wave_of("api:lint"));
        assert!(
            wave_of("api:lint")
                < waves
                    .iter()
                    .rposition(|w| w.iter().any(|n| n.ends_with("report")))
                    .unwrap()
        );
        std::fs::remove_dir_all(&root).ok();
    }

    fn prefetch_config() -> crate::config::CiabattaConfig {
        serde_yaml_ng::from_str(
            "registries:\n  nexus:\n    url: https://nexus.example\n    type: nexus\n    repository: raw\n  \
             images:\n    url: registry.example\n    type: docker\n",
        )
        .unwrap()
    }

    fn graph_of(steps: Vec<RunStep>) -> WorkflowGraph {
        WorkflowGraph {
            workflows: vec!["build".into()],
            units: Vec::new(),
            steps,
            env_files: Vec::new(),
            required_env: Vec::new(),
        }
    }

    fn pull(name: &str, registry: &str) -> RunStep {
        RunStep {
            name: name.into(),
            kind: Some("pull".into()),
            registry: Some(registry.into()),
            artifact: Some("vendor".into()),
            publish_path: serde_yaml_ng::from_str("team/app.tgz").ok(),
            ..Default::default()
        }
    }

    fn cmd(name: &str, needs: &[&str]) -> RunStep {
        RunStep {
            name: name.into(),
            run: Some("true".into()),
            needs: needs.iter().map(|n| n.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn prefetch_goes_in_front_of_every_root_and_fetches_the_registry_pulls() {
        let mut graph = graph_of(vec![
            pull("vendor", "nexus"),
            pull("image", "images"),
            RunStep {
                run: Some("./fetch.sh".into()),
                ..pull("scripted", "nexus")
            },
            cmd("lint", &[]),
            cmd("compile", &["vendor"]),
            RunStep {
                background: true,
                ..cmd("mock", &[])
            },
        ]);
        let fetched = insert_prefetch(&mut graph, &prefetch_config()).unwrap();
        // Images live in the container engine; a pull with its own command
        // fetches however it fetches.
        assert_eq!(fetched, vec!["vendor".to_string()]);

        let node = &graph.steps[0];
        assert_eq!(node.name, PREFETCH_NODE);
        assert!(node.is_prefetch() && node.has_action());
        assert_eq!(node.prefetch.len(), 1);

        let by = |name: &str| graph.steps.iter().find(|s| s.name == name).unwrap();
        for root in ["vendor", "image", "scripted", "lint"] {
            assert_eq!(by(root).needs, vec![PREFETCH_NODE.to_string()], "{root}");
        }
        assert_eq!(by("compile").needs, vec!["vendor".to_string()]);
        assert!(
            by("mock").needs.is_empty(),
            "a background task waits for nothing"
        );
        assert!(by("vendor").prefetched && !by("image").prefetched);

        // And it still compiles into a run.
        into_run(graph).unwrap();
    }

    #[test]
    fn no_registry_pulls_leaves_the_graph_alone() {
        let mut graph = graph_of(vec![cmd("lint", &[]), pull("image", "images")]);
        assert!(
            insert_prefetch(&mut graph, &prefetch_config())
                .unwrap()
                .is_empty()
        );
        assert_eq!(graph.steps.len(), 2);
        assert!(graph.steps.iter().all(|s| s.name != PREFETCH_NODE));
    }

    #[test]
    fn a_step_already_called_prefetch_is_refused() {
        let mut graph = graph_of(vec![cmd("prefetch", &[]), pull("vendor", "nexus")]);
        let err = insert_prefetch(&mut graph, &prefetch_config()).unwrap_err();
        assert!(format!("{err}").contains("--no-prefetch"), "{err}");
    }
}

//! `drft impact`: list the nodes transitively affected by a change to the seed
//! paths, as a flat, instruction-bearing list sorted by review priority. Each
//! entry carries every edge that connects it to what reached it, so a node one
//! hop from two changed files names both. The review priority is computed inline
//! over the composed graph, from each node's transitive dependents and its
//! betweenness, and only orders the list — there is no separate analyses layer.
//!
//! A seed is a node or a path that current edges still point at, such as a
//! deleted file: the files linking it are its dependents. A seed one hop from
//! another seed in the walked direction is reported too, because a caller that
//! changed both still has to check one against the other: inbound, a seed linking
//! another seed; outbound, a seed another seed links; both ways, either.
//!
//! Traversal is cycle-safe (a distance map), so a dependency cycle resolves
//! without looping.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::model::{Edge, Graph};
use crate::parsers::KeyStep;

/// Adjacency: a path mapped to the edges that touch it on one side.
type Adjacency<'a> = HashMap<&'a str, Vec<&'a Edge>>;

/// Render line numbers as a `:n,m` suffix, or empty when there are none.
pub fn lines_suffix(lines: &[usize]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let joined = lines
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(",");
    format!(":{joined}")
}

/// Which way to walk from the seed. Inbound (the default) finds dependents —
/// what must be reviewed when the seed changes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Inbound,
    Outbound,
    Both,
}

/// One edge connecting an impacted node to a node one hop nearer the seeds: the
/// relationship to check. Its links all live in `source`.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ImpactEdge {
    pub source: String,
    pub target: String,
    /// Each place `source` links `target`, in line order.
    pub links: Vec<ImpactLink>,
}

/// One link as its parser read it, so a reader can find and judge it without
/// opening the file. An edge no parser located, such as a symlink's, has none.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub struct ImpactLink {
    /// The line in `source`, when the parser located one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// The destination as the parser read it, before path resolution, fragment
    /// included: `./setup.md#install`, where the resolved target is `setup.md`.
    pub written: String,
    /// The fragment alone, `#install`, when the link carries one. A value that
    /// is itself a fragment-shaped target, such as frontmatter's `#overview`,
    /// has none. Text renders it; JSON already carries it inside `written`.
    #[serde(skip)]
    pub fragment: Option<String>,
    /// Where a frontmatter value sits in its block; empty for a body link.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub key_path: Vec<KeyStep>,
}

impl ImpactEdge {
    fn from_edge(edge: &Edge) -> Self {
        let mut links: Vec<ImpactLink> = edge
            .occurrences()
            .map(|occurrence| {
                let text = |key: &str| occurrence.get(key).and_then(serde_json::Value::as_str);
                // `link` is the resolved target plus its fragment; `raw` is the
                // spelling, present only where resolution moved the path.
                let fragment = text("link")
                    .and_then(|link| link.strip_prefix(edge.target.as_str()))
                    .filter(|fragment| !fragment.is_empty());
                let base = text("raw").unwrap_or(edge.target.as_str());
                ImpactLink {
                    line: occurrence
                        .get("line")
                        .and_then(serde_json::Value::as_u64)
                        .map(|line| line as usize),
                    written: format!("{base}{}", fragment.unwrap_or("")),
                    fragment: fragment.map(str::to_string),
                    key_path: occurrence
                        .get("key_path")
                        .and_then(|path| serde_json::from_value(path.clone()).ok())
                        .unwrap_or_default(),
                }
            })
            .collect();
        links.sort();
        links.dedup();
        ImpactEdge {
            source: edge.source.clone(),
            target: edge.target.clone(),
            links,
        }
    }

    /// The located lines, sorted and deduped.
    pub fn lines(&self) -> Vec<usize> {
        let mut lines: Vec<usize> = self.links.iter().filter_map(|link| link.line).collect();
        lines.dedup();
        lines
    }
}

/// One impacted node with the edges that reached it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Impacted {
    pub node: String,
    /// Hops from the nearest other seed. A seed linked from or to another seed
    /// is at depth 1.
    pub depth: usize,
    /// Whether this node is itself one of the seeds.
    pub seed: bool,
    /// Every edge, in the traversed direction, between this node and a node at
    /// `depth - 1`.
    pub edges: Vec<ImpactEdge>,
    pub fix: String,
}

/// Each edge at `node` paired with the node at its other end. With `away`, the
/// edges lead outward along the traversal — inbound to the files linking `node`,
/// outbound to the files it links. Without it, they lead back toward the seeds.
fn ends<'g>(
    forward: &Adjacency<'g>,
    reverse: &Adjacency<'g>,
    direction: Direction,
    node: &str,
    away: bool,
) -> Vec<(&'g Edge, &'g str)> {
    let mut out = Vec::new();
    if matches!(direction, Direction::Inbound | Direction::Both) {
        let side = if away { reverse } else { forward };
        for &edge in side.get(node).into_iter().flatten() {
            let other = if away { &edge.source } else { &edge.target };
            out.push((edge, other.as_str()));
        }
    }
    if matches!(direction, Direction::Outbound | Direction::Both) {
        let side = if away { forward } else { reverse };
        for &edge in side.get(node).into_iter().flatten() {
            let other = if away { &edge.target } else { &edge.source };
            out.push((edge, other.as_str()));
        }
    }
    out
}

/// The shortest distance from the nearest seed to every node the walk reaches
/// within `max_depth`, and the seeds themselves, at distance 0. A seed is a node
/// or a path some edge targets; anything else is skipped.
fn reach<'g>(
    graph: &'g Graph,
    forward: &Adjacency<'g>,
    reverse: &Adjacency<'g>,
    seeds: &[String],
    direction: Direction,
    max_depth: Option<usize>,
) -> (HashMap<&'g str, usize>, HashSet<&'g str>) {
    let mut distance: HashMap<&str, usize> = HashMap::new();
    let mut seed_set: HashSet<&str> = HashSet::new();
    let mut queue: VecDeque<&str> = VecDeque::new();
    for seed in seeds {
        let Some(seed) = graph
            .nodes
            .get_key_value(seed)
            .map(|(key, _)| key.as_str())
            .or_else(|| reverse.get_key_value(seed.as_str()).map(|(key, _)| *key))
        else {
            continue;
        };
        if seed_set.insert(seed) {
            distance.insert(seed, 0);
            queue.push_back(seed);
        }
    }

    while let Some(node) = queue.pop_front() {
        let depth = distance[node];
        if max_depth.is_some_and(|max| depth >= max) {
            continue;
        }
        for (_, next) in ends(forward, reverse, direction, node, true) {
            if !distance.contains_key(next) {
                distance.insert(next, depth + 1);
                queue.push_back(next);
            }
        }
    }
    (distance, seed_set)
}

/// How many entries `compute` would add with no depth bound: the nodes whose
/// shortest distance from a seed exceeds `max_depth`. Every such node is
/// reported once the bound is lifted, since it is reached through a node one
/// hop nearer. The bound must be positive, as the CLI requires: at 0, `compute`
/// also withholds the seeds it would report at depth 1, which this does not
/// count.
pub fn beyond_depth(
    graph: &Graph,
    seeds: &[String],
    direction: Direction,
    max_depth: Option<usize>,
) -> usize {
    let Some(max) = max_depth else {
        return 0;
    };
    debug_assert!(max > 0, "a depth bound is positive");
    let (forward, reverse) = adjacency(graph);
    let (distance, _) = reach(graph, &forward, &reverse, seeds, direction, None);
    distance.values().filter(|&&dist| dist > max).count()
}

/// Compute the impacted set for `seeds`, in review order. A seed is a node or a
/// path some edge targets; anything else is skipped.
pub fn compute(
    graph: &Graph,
    seeds: &[String],
    direction: Direction,
    max_depth: Option<usize>,
) -> Vec<Impacted> {
    let (forward, reverse) = adjacency(graph);
    let betweenness = betweenness(graph);
    let (distance, seed_set) = reach(graph, &forward, &reverse, seeds, direction, max_depth);

    // A non-seed is reported at its distance. A seed is reported at depth 1 when
    // another seed reaches it in one hop. Either way its edges are the ones to
    // nodes one hop nearer: for a seed, the other seeds.
    let mut ranked: Vec<(f64, Impacted)> = Vec::new();
    for (&node, &dist) in &distance {
        let seed = seed_set.contains(node);
        let depth = if seed { 1 } else { dist };
        if max_depth.is_some_and(|max| depth > max) {
            continue;
        }
        let mut edges: Vec<ImpactEdge> = Vec::new();
        for (edge, other) in ends(&forward, &reverse, direction, node, false) {
            let nearer = if seed {
                other != node && seed_set.contains(other)
            } else {
                distance.get(other) == Some(&(depth - 1))
            };
            if nearer {
                edges.push(ImpactEdge::from_edge(edge));
            }
        }
        if edges.is_empty() {
            continue;
        }
        edges.sort_by(|a, b| (&a.source, &a.target).cmp(&(&b.source, &b.target)));
        edges.dedup();
        let fix = fix(graph, node, seed, &edges);
        // Review priority: transitive dependents divided by depth, plus
        // betweenness. The node key breaks ties.
        let priority = reverse_reach_count(&reverse, node) as f64 / depth as f64
            + betweenness.get(node).copied().unwrap_or(0.0);
        ranked.push((
            priority,
            Impacted {
                node: node.to_string(),
                depth,
                seed,
                edges,
                fix,
            },
        ));
    }

    ranked.sort_by(|(pa, a), (pb, b)| {
        pb.partial_cmp(pa)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.node.cmp(&b.node))
    });
    ranked.into_iter().map(|(_, item)| item).collect()
}

/// The review instruction for one impacted node, stated as what links what,
/// never as who changed what. A link is a claim its source makes about its
/// target, so for a target in the graph the instruction is to check the source
/// against the target, whichever end is the impacted node and whichever way the
/// walk ran. A seed's edges all join it to another seed, and then either end
/// may be the one out of date, so the pair is checked against each other,
/// unless one end is a path not in the graph. The instruction for a live link
/// names every file rather than using a pronoun, and holds before an edit and
/// after it. A path that is not in the graph is named as such, since there is
/// nothing there to review. It may be missing or excluded by an ignore rule,
/// and a missing one may be deleted or may never have existed, so the wording
/// assumes none of these. It says "each link" rather than counting, because
/// identical links on one line are recorded once. A URI is not a path, and
/// keeps the ordinary wording.
fn fix(graph: &Graph, node: &str, seed: bool, edges: &[ImpactEdge]) -> String {
    let absent = |path: &str| !crate::util::is_uri(path) && !graph.nodes.contains_key(path);
    let lines = |edges: &[&ImpactEdge]| {
        let mut lines: Vec<usize> = edges.iter().flat_map(|e| e.lines()).collect();
        lines.sort_unstable();
        lines.dedup();
        lines_suffix(&lines)
    };
    let names = |paths: Vec<&str>| paths.join(", ");
    // What to do about `links` live edges from `holders` to `linked`.
    let check = |holders: &[&str], linked: &str, links: usize| {
        if seed && links > 1 {
            "both ends of each link were passed in, so check each pair against each other"
                .to_string()
        } else if seed {
            format!(
                "both ends were passed in, so check {} and {linked} against each other",
                holders[0]
            )
        } else {
            let verb = if holders.len() == 1 {
                "agrees"
            } else {
                "agree"
            };
            format!(
                "check that {} still {verb} with {linked}",
                holders.join(", ")
            )
        }
    };
    let located = |edges: &[&ImpactEdge]| {
        edges
            .iter()
            .map(|e| format!("{}{}", e.source, lines_suffix(&e.lines())))
            .collect::<Vec<_>>()
            .join(", ")
    };

    let mut parts = Vec::new();
    let (live, gone): (Vec<&ImpactEdge>, Vec<&ImpactEdge>) = edges
        .iter()
        .filter(|edge| edge.source == node)
        .partition(|edge| !absent(&edge.target));
    if !live.is_empty() {
        let targets = names(live.iter().map(|e| e.target.as_str()).collect());
        parts.push(format!(
            "{node}{} links {targets} — {}",
            lines(&live),
            check(&[node], &targets, live.len()),
        ));
    }
    // One clause per absent target, since each may be absent for a different
    // reason and the exception has to apply to each on its own.
    for edge in &gone {
        parts.push(format!(
            "{} is not in the graph, so {node}{} links a path drft cannot resolve — repair or remove each link to it, or restore the file, unless the path is excluded from the graph on purpose",
            edge.target,
            lines_suffix(&edge.lines()),
        ));
    }
    let sources: Vec<&ImpactEdge> = edges.iter().filter(|edge| edge.source != node).collect();
    if !sources.is_empty() {
        let verb = if sources.len() == 1 { "links" } else { "link" };
        if absent(node) {
            parts.push(format!(
                "{} {verb} {node}, which is not in the graph — repair or remove each link to it, unless the path is excluded from the graph on purpose",
                located(&sources),
            ));
        } else {
            let holders: Vec<&str> = sources.iter().map(|e| e.source.as_str()).collect();
            parts.push(format!(
                "{} {verb} {node} — {}",
                located(&sources),
                check(&holders, node, sources.len()),
            ));
        }
    }
    parts.join("; ")
}

/// Findings qualifying this graph read and the edges inspected by this traversal.
/// Historical pairs use the current expansion frontier and never extend reach.
#[allow(clippy::too_many_arguments)]
pub fn diagnostics(
    graph: &Graph,
    seeds: &[String],
    direction: Direction,
    max_depth: Option<usize>,
    impacted: &[Impacted],
    lock: Option<&crate::lock::Lock>,
    config: &crate::config::Config,
    build_findings: Vec<crate::diagnostic::Finding>,
) -> Vec<crate::diagnostic::Finding> {
    use crate::rules::{check, staleness, structural};

    // Seeds have distance zero even when another seed can reach them. The
    // existing multi-source traversal supplies shortest distances for all others.
    // The same seeds `compute` traverses: nodes, and paths current edges target.
    let targets: HashSet<&str> = graph.edges.iter().map(|e| e.target.as_str()).collect();
    let frontier: HashSet<&str> = seeds
        .iter()
        .filter(|seed| graph.nodes.contains_key(*seed) || targets.contains(seed.as_str()))
        .map(|seed| (seed.as_str(), 0))
        .chain(impacted.iter().map(|item| (item.node.as_str(), item.depth)))
        .filter(|(_, depth)| max_depth.is_none_or(|max| *depth < max))
        .map(|(node, _)| node)
        .collect();
    let inspected = |source: &str, target: &str| match direction {
        Direction::Inbound => frontier.contains(target),
        Direction::Outbound => frontier.contains(source),
        Direction::Both => frontier.contains(source) || frontier.contains(target),
    };
    let edges: Vec<_> = graph
        .edges
        .iter()
        .filter(|edge| inspected(&edge.source, &edge.target))
        .collect();
    let mut findings = build_findings;
    findings.extend(structural::evaluate_edges(
        graph,
        &edges,
        &config.anchor_namespaces(),
    ));
    if let Some(lock) = lock {
        findings.extend(
            staleness::evaluate(graph, lock)
                .into_iter()
                .filter(|finding| match finding.name.as_str() {
                    "removed-edge" => finding
                        .target
                        .as_deref()
                        .is_some_and(|target| inspected(&finding.subject, target)),
                    "removed-node" => lock.nodes.get(&finding.subject).is_some_and(|node| {
                        node.edges
                            .keys()
                            .any(|target| inspected(&finding.subject, target))
                    }),
                    _ => false,
                }),
        );
    }
    check::apply_policy(findings, config)
}

/// Build forward (source → targets) and reverse (target → sources) adjacency
/// from the composed graph's edges.
fn adjacency(graph: &Graph) -> (Adjacency<'_>, Adjacency<'_>) {
    let mut forward: Adjacency = HashMap::new();
    let mut reverse: Adjacency = HashMap::new();
    for edge in &graph.edges {
        forward.entry(edge.source.as_str()).or_default().push(edge);
        reverse.entry(edge.target.as_str()).or_default().push(edge);
    }
    (forward, reverse)
}

/// Count the nodes transitively reachable from `node` along reverse edges — its
/// transitive dependents.
fn reverse_reach_count(reverse: &Adjacency, node: &str) -> usize {
    let mut visited: HashSet<&str> = HashSet::new();
    visited.insert(node);
    let mut queue: VecDeque<&str> = VecDeque::new();
    queue.push_back(node);
    let mut count = 0;
    while let Some(current) = queue.pop_front() {
        for edge in reverse.get(current).into_iter().flatten() {
            let dependent = edge.source.as_str();
            if visited.insert(dependent) {
                count += 1;
                queue.push_back(dependent);
            }
        }
    }
    count
}

/// Betweenness centrality (Brandes' algorithm, directed) over the resolved node
/// set and internal edges (both endpoints are graph nodes).
fn betweenness(graph: &Graph) -> HashMap<&str, f64> {
    let nodes: Vec<&str> = graph.nodes.keys().map(String::as_str).collect();
    let mut centrality: HashMap<&str, f64> = nodes.iter().map(|&n| (n, 0.0)).collect();

    let n = nodes.len();
    if n <= 2 {
        return centrality;
    }

    // Internal forward adjacency: edges whose target is a graph node.
    let node_set: HashSet<&str> = nodes.iter().copied().collect();
    let mut forward: HashMap<&str, Vec<&str>> = HashMap::new();
    for edge in &graph.edges {
        if node_set.contains(edge.target.as_str()) {
            forward
                .entry(edge.source.as_str())
                .or_default()
                .push(edge.target.as_str());
        }
    }

    for &s in &nodes {
        let mut stack: Vec<&str> = Vec::new();
        let mut predecessors: HashMap<&str, Vec<&str>> =
            nodes.iter().map(|&n| (n, Vec::new())).collect();
        let mut sigma: HashMap<&str, f64> = nodes.iter().map(|&n| (n, 0.0)).collect();
        let mut dist: HashMap<&str, i64> = nodes.iter().map(|&n| (n, -1)).collect();

        sigma.insert(s, 1.0);
        dist.insert(s, 0);

        let mut queue = VecDeque::new();
        queue.push_back(s);

        while let Some(v) = queue.pop_front() {
            stack.push(v);
            let v_dist = dist[v];
            for &w in forward.get(v).into_iter().flatten() {
                if dist[w] < 0 {
                    dist.insert(w, v_dist + 1);
                    queue.push_back(w);
                }
                if dist[w] == v_dist + 1 {
                    *sigma.get_mut(w).unwrap() += sigma[v];
                    predecessors.get_mut(w).unwrap().push(v);
                }
            }
        }

        let mut delta: HashMap<&str, f64> = nodes.iter().map(|&n| (n, 0.0)).collect();
        while let Some(w) = stack.pop() {
            // Each w is popped once, so its predecessor list is read once — take
            // it instead of cloning.
            let preds = std::mem::take(predecessors.get_mut(w).unwrap());
            for v in preds {
                let contribution = (sigma[v] / sigma[w]) * (1.0 + delta[w]);
                *delta.get_mut(v).unwrap() += contribution;
            }
            if w != s {
                *centrality.get_mut(w).unwrap() += delta[w];
            }
        }
    }

    let norm = ((n - 1) * (n - 2)) as f64;
    for score in centrality.values_mut() {
        *score /= norm;
    }
    centrality
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose::compose;
    use crate::model::{Edge, GraphSet, Metadata, Node};
    use serde_json::json;

    fn fs_node() -> Node {
        Node::new(
            json!({ "type": "file", "hash": "b3:x" })
                .as_object()
                .unwrap()
                .clone(),
        )
    }

    /// Build a composed graph from (source, target) edges; every referenced path
    /// becomes an fs node.
    fn graph_from(edges: &[(&str, &str)]) -> Graph {
        let mut fs = Graph::labeled("fs");
        for (s, t) in edges {
            fs.set_node(*s, fs_node());
            fs.set_node(*t, fs_node());
            fs.add_edge(Edge::new(*s, *t));
        }
        compose(&GraphSet::new(vec![fs]))
    }

    fn impacted_nodes(impacted: &[Impacted]) -> Vec<&str> {
        impacted.iter().map(|i| i.node.as_str()).collect()
    }

    #[test]
    fn inbound_finds_transitive_dependents() {
        // a -> b -> c: impact of c is b (depth 1) and a (depth 2).
        let graph = graph_from(&[("a.md", "b.md"), ("b.md", "c.md")]);
        let impacted = compute(&graph, &["c.md".into()], Direction::Inbound, None);
        let nodes = impacted_nodes(&impacted);
        assert!(nodes.contains(&"b.md"));
        assert!(nodes.contains(&"a.md"));
        let b = impacted.iter().find(|i| i.node == "b.md").unwrap();
        assert_eq!(b.depth, 1);
        assert_eq!(targets(b), vec!["c.md"]);
        let a = impacted.iter().find(|i| i.node == "a.md").unwrap();
        assert_eq!(a.depth, 2);
        assert_eq!(targets(a), vec!["b.md"], "reached through b, not c");
    }

    fn targets(item: &Impacted) -> Vec<&str> {
        item.edges.iter().map(|e| e.target.as_str()).collect()
    }

    #[test]
    fn a_node_one_hop_from_two_seeds_names_both() {
        // Inbound, doc links a and b. One `via` used to name only one of them.
        let graph = graph_from(&[("doc.md", "a.md"), ("doc.md", "b.md")]);
        let impacted = compute(
            &graph,
            &["a.md".into(), "b.md".into()],
            Direction::Inbound,
            None,
        );
        assert_eq!(impacted.len(), 1);
        assert_eq!(targets(&impacted[0]), vec!["a.md", "b.md"]);
        assert!(!impacted[0].seed);
        assert_eq!(
            impacted[0].fix,
            "doc.md links a.md, b.md — check that doc.md still agrees with a.md, b.md"
        );
        // Outbound, the node both seeds link names both.
        let graph = graph_from(&[("a.md", "doc.md"), ("b.md", "doc.md")]);
        let impacted = compute(
            &graph,
            &["a.md".into(), "b.md".into()],
            Direction::Outbound,
            None,
        );
        assert_eq!(impacted_nodes(&impacted), vec!["doc.md"]);
        let sources: Vec<&str> = impacted[0]
            .edges
            .iter()
            .map(|e| e.source.as_str())
            .collect();
        assert_eq!(sources, vec!["a.md", "b.md"]);
        // Walking outbound, the file to check is still the one holding the link.
        assert_eq!(
            impacted[0].fix,
            "a.md, b.md link doc.md — check that a.md, b.md still agree with doc.md"
        );
    }

    #[test]
    fn a_seed_linking_another_seed_is_reported() {
        // The caller changed doc and src, and doc links src: doc still has to be
        // checked against src. Seeds used to be excluded from the result.
        let graph = graph_from(&[("doc.md", "src.md"), ("other.md", "doc.md")]);
        let impacted = compute(
            &graph,
            &["src.md".into(), "doc.md".into()],
            Direction::Inbound,
            None,
        );
        let doc = impacted.iter().find(|i| i.node == "doc.md").unwrap();
        assert!(doc.seed);
        assert_eq!(doc.depth, 1);
        assert_eq!(targets(doc), vec!["src.md"]);
        let other = impacted.iter().find(|i| i.node == "other.md").unwrap();
        assert!(!other.seed);
        assert_eq!(other.depth, 1, "one hop from the seed doc.md");
        assert!(
            !impacted.iter().any(|i| i.node == "src.md"),
            "src.md links no seed, so it is not a dependent"
        );
    }

    #[test]
    fn the_seed_reported_for_a_seed_pair_follows_the_direction() {
        // doc links src, and both are seeds. Each direction reports the seed the
        // other one reaches in one hop: inbound the linking file, outbound the
        // linked one, both ways each of them.
        let graph = graph_from(&[("doc.md", "src.md")]);
        let seeds = ["src.md".to_string(), "doc.md".to_string()];
        for (label, direction, expected) in [
            ("inbound", Direction::Inbound, vec!["doc.md"]),
            ("outbound", Direction::Outbound, vec!["src.md"]),
            ("both", Direction::Both, vec!["doc.md", "src.md"]),
        ] {
            let impacted = compute(&graph, &seeds, direction, None);
            let mut nodes = impacted_nodes(&impacted);
            nodes.sort_unstable();
            assert_eq!(nodes, expected, "{label}");
            for item in &impacted {
                assert!(item.seed && item.depth == 1, "{label}: {item:?}");
                assert_eq!(targets(item), vec!["src.md"], "{label}");
                // Either end may be the one out of date, whichever was reported.
                assert_eq!(
                    item.fix,
                    "doc.md links src.md — both ends were passed in, so check doc.md and src.md against each other",
                    "{label}"
                );
            }
        }
    }

    #[test]
    fn a_seed_linking_two_seeds_checks_each_pair() {
        let graph = graph_from(&[("doc.md", "a.md"), ("doc.md", "b.md")]);
        let seeds = ["doc.md".to_string(), "a.md".into(), "b.md".into()];
        let impacted = compute(&graph, &seeds, Direction::Inbound, None);
        assert_eq!(impacted_nodes(&impacted), vec!["doc.md"]);
        assert_eq!(
            impacted[0].fix,
            "doc.md links a.md, b.md — both ends of each link were passed in, so check each pair against each other"
        );
        // The same from the linked side: two seeds linking a third.
        let graph = graph_from(&[("a.md", "doc.md"), ("b.md", "doc.md")]);
        let impacted = compute(&graph, &seeds, Direction::Outbound, None);
        assert_eq!(impacted_nodes(&impacted), vec!["doc.md"]);
        assert_eq!(
            impacted[0].fix,
            "a.md, b.md link doc.md — both ends of each link were passed in, so check each pair against each other"
        );
    }

    #[test]
    fn a_zero_depth_bound_reports_no_seed_pairs() {
        // The CLI refuses `--depth 0`, but the library takes `Some(0)` as "no
        // hops", which a seed pair at depth 1 would exceed.
        let graph = graph_from(&[("doc.md", "src.md")]);
        let seeds = ["src.md".to_string(), "doc.md".to_string()];
        assert!(compute(&graph, &seeds, Direction::Inbound, Some(0)).is_empty());
        assert_eq!(
            compute(&graph, &seeds, Direction::Inbound, Some(1)).len(),
            1
        );
    }

    #[test]
    fn a_seed_with_no_node_reaches_the_files_still_linking_it() {
        // gone.md was deleted; doc.md still links it.
        let mut fs = Graph::labeled("fs");
        fs.set_node("doc.md", fs_node());
        fs.add_edge(Edge::new("doc.md", "gone.md"));
        let graph = compose(&GraphSet::new(vec![fs]));
        let impacted = compute(&graph, &["gone.md".into()], Direction::Inbound, None);
        assert_eq!(impacted_nodes(&impacted), vec!["doc.md"]);
        assert_eq!(targets(&impacted[0]), vec!["gone.md"]);
        assert!(
            compute(&graph, &["never.md".into()], Direction::Inbound, None).is_empty(),
            "a path nothing links and no node holds is no seed"
        );
    }

    #[test]
    fn inbound_surfaces_link_lines() {
        // A dependent links its target on lines 12 and 49. Inbound impact carries
        // those lines on the dependent and into its fix instruction.
        let mut g = Graph::labeled("composed");
        g.set_node("dependent.md", fs_node());
        g.set_node("dep.md", fs_node());
        let mut meta = Metadata::new();
        meta.insert(
            "@markdown".into(),
            json!({ "occurrences": [{ "line": 49 }, { "line": 12 }] }),
        );
        g.add_edge(Edge::with_metadata("dependent.md", "dep.md", meta));

        let inbound = compute(&g, &["dep.md".into()], Direction::Inbound, None);
        let d = inbound.iter().find(|i| i.node == "dependent.md").unwrap();
        assert_eq!(d.edges[0].lines(), vec![12, 49], "sorted, deduped");
        assert!(
            d.fix.starts_with("dependent.md:12,49 links dep.md"),
            "got: {}",
            d.fix
        );

        // Outbound lists the dependency. The edge still names the seed as its
        // source, so the lines stay attached to the file that holds the link.
        let outbound = compute(&g, &["dependent.md".into()], Direction::Outbound, None);
        let dep = outbound.iter().find(|i| i.node == "dep.md").unwrap();
        assert_eq!(dep.edges[0].source, "dependent.md");
        assert_eq!(dep.edges[0].lines(), vec![12, 49]);
        assert!(
            dep.fix.starts_with("dependent.md:12,49 links dep.md"),
            "got: {}",
            dep.fix
        );
    }

    #[test]
    fn a_link_is_reported_as_written() {
        // The author wrote `./dep.md#usage` on line 3 and `dep.md` on line 8; the
        // edge resolves both to `dep.md`.
        let mut g = Graph::labeled("composed");
        g.set_node("dependent.md", fs_node());
        g.set_node("dep.md", fs_node());
        let mut meta = Metadata::new();
        meta.insert(
            "@markdown".into(),
            json!({ "occurrences": [
                { "line": 3, "link": "dep.md#usage", "raw": "./dep.md" },
                { "line": 8 }
            ] }),
        );
        g.add_edge(Edge::with_metadata("dependent.md", "dep.md", meta));
        let impacted = compute(&g, &["dep.md".into()], Direction::Inbound, None);
        let written: Vec<(Option<usize>, &str)> = impacted[0].edges[0]
            .links
            .iter()
            .map(|l| (l.line, l.written.as_str()))
            .collect();
        assert_eq!(
            written,
            vec![(Some(3), "./dep.md#usage"), (Some(8), "dep.md")]
        );
    }

    #[test]
    fn a_frontmatter_link_carries_its_key_path() {
        // Two keys name dep.md on line 2. Each link keeps its own path, so the
        // relation reaches the reader, and the pair does not dedup into one.
        let mut g = Graph::labeled("composed");
        g.set_node("dependent.md", fs_node());
        g.set_node("dep.md", fs_node());
        let mut meta = Metadata::new();
        meta.insert(
            "@meta".into(),
            json!({ "occurrences": [
                { "line": 2, "key_path": ["rel", 1, "see_also"] },
                { "line": 2, "key_path": ["rel", 0, "depends_on"] }
            ] }),
        );
        g.add_edge(Edge::with_metadata("dependent.md", "dep.md", meta));
        let impacted = compute(&g, &["dep.md".into()], Direction::Inbound, None);
        assert_eq!(
            serde_json::to_value(&impacted[0].edges[0].links).unwrap(),
            json!([
                { "line": 2, "written": "dep.md", "key_path": ["rel", 0, "depends_on"] },
                { "line": 2, "written": "dep.md", "key_path": ["rel", 1, "see_also"] }
            ])
        );
    }

    #[test]
    fn cycle_terminates() {
        // a -> b -> c -> a: impact of a is b and c, no infinite loop.
        let graph = graph_from(&[("a.md", "b.md"), ("b.md", "c.md"), ("c.md", "a.md")]);
        let impacted = compute(&graph, &["a.md".into()], Direction::Inbound, None);
        let nodes = impacted_nodes(&impacted);
        assert_eq!(
            nodes.len(),
            2,
            "the lone seed is reached once, never reported"
        );
        assert!(nodes.contains(&"b.md") && nodes.contains(&"c.md"));
    }

    #[test]
    fn depth_limit_truncates() {
        let graph = graph_from(&[("a.md", "b.md"), ("b.md", "c.md")]);
        let impacted = compute(&graph, &["c.md".into()], Direction::Inbound, Some(1));
        let nodes = impacted_nodes(&impacted);
        assert_eq!(nodes, vec!["b.md"], "depth 1 stops before a.md");
    }

    #[test]
    fn outbound_finds_dependencies() {
        let graph = graph_from(&[("a.md", "b.md"), ("b.md", "c.md")]);
        let impacted = compute(&graph, &["a.md".into()], Direction::Outbound, None);
        let nodes = impacted_nodes(&impacted);
        assert!(nodes.contains(&"b.md") && nodes.contains(&"c.md"));
    }

    #[test]
    fn reach_count_counts_transitive_dependents() {
        let graph = graph_from(&[("a.md", "b.md"), ("b.md", "c.md")]);
        let (_, reverse) = adjacency(&graph);
        // c.md has two transitive dependents, b.md one.
        assert_eq!(reverse_reach_count(&reverse, "c.md"), 2);
        assert_eq!(reverse_reach_count(&reverse, "b.md"), 1);
    }

    /// The nodes past the bound are counted once each, in the walked direction,
    /// and none remain when there is no bound.
    #[test]
    fn beyond_depth_counts_what_lifting_the_bound_adds() {
        // a -> b -> c -> d, and e -> c.
        let graph = graph_from(&[
            ("a.md", "b.md"),
            ("b.md", "c.md"),
            ("c.md", "d.md"),
            ("e.md", "c.md"),
        ]);
        let seeds = ["d.md".to_string()];
        assert_eq!(beyond_depth(&graph, &seeds, Direction::Inbound, Some(1)), 3);
        assert_eq!(beyond_depth(&graph, &seeds, Direction::Inbound, Some(2)), 1);
        assert_eq!(beyond_depth(&graph, &seeds, Direction::Inbound, Some(3)), 0);
        assert_eq!(beyond_depth(&graph, &seeds, Direction::Inbound, None), 0);
        assert_eq!(
            beyond_depth(&graph, &seeds, Direction::Outbound, Some(1)),
            0
        );
        let listed = compute(&graph, &seeds, Direction::Inbound, Some(1)).len();
        let all = compute(&graph, &seeds, Direction::Inbound, None).len();
        assert_eq!(all - listed, 3);
    }

    /// A target that is not in the graph is named as such, apart from the live
    /// targets beside it and from any other absent target, since each may be
    /// absent for its own reason; a URI keeps the ordinary wording.
    #[test]
    fn fix_names_a_target_that_is_not_in_the_graph() {
        let mut fs = Graph::labeled("fs");
        fs.set_node("doc.md", fs_node());
        fs.set_node("live.md", fs_node());
        fs.add_edge(Edge::new("doc.md", "live.md"));
        fs.add_edge(Edge::new("doc.md", "gone.md"));
        fs.add_edge(Edge::new("doc.md", "https://example.com/x"));
        fs.add_edge(Edge::new("doc.md", "lost.md"));
        let graph = compose(&GraphSet::new(vec![fs]));
        let seeds = ["live.md".to_string(), "gone.md".to_string()];
        let inbound = compute(&graph, &seeds, Direction::Inbound, None);
        assert_eq!(
            inbound[0].fix,
            "doc.md links live.md — check that doc.md still agrees with live.md; gone.md is not in the graph, so doc.md links a path drft cannot resolve — repair or remove each link to it, or restore the file, unless the path is excluded from the graph on purpose"
        );
        let both_gone = compute(
            &graph,
            &["gone.md".into(), "lost.md".into()],
            Direction::Inbound,
            None,
        );
        assert_eq!(
            both_gone[0].fix,
            "gone.md is not in the graph, so doc.md links a path drft cannot resolve — repair or remove each link to it, or restore the file, unless the path is excluded from the graph on purpose; lost.md is not in the graph, so doc.md links a path drft cannot resolve — repair or remove each link to it, or restore the file, unless the path is excluded from the graph on purpose"
        );
        let outbound = compute(&graph, &["doc.md".into()], Direction::Outbound, None);
        let fix = |node: &str| {
            outbound
                .iter()
                .find(|i| i.node == node)
                .unwrap()
                .fix
                .clone()
        };
        assert_eq!(
            fix("gone.md"),
            "doc.md links gone.md, which is not in the graph — repair or remove each link to it, unless the path is excluded from the graph on purpose"
        );
        assert_eq!(
            fix("https://example.com/x"),
            "doc.md links https://example.com/x — check that doc.md still agrees with https://example.com/x"
        );
    }
}

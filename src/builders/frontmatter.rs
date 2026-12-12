//! The `frontmatter` builder: emits link edges from the values under declared
//! keys, plus the parsed frontmatter block as metadata on the file it read.
//! It is colocated — its metadata is about its own file — so its drift rides the
//! file's `fs` hash; it contributes no hash of its own.

use globset::GlobSet;

use crate::builders::{LinkPolicy, link_edges};
use crate::diagnostic::Finding;
use crate::model::{Graph, Node};
use crate::parsers::Parser;
use crate::parsers::frontmatter::{FrontmatterParser, UNREADABLE_FRONTMATTER};

/// Build the `frontmatter` graph fragment from text files, labeled `label`.
/// `filter` scopes which paths the builder reads (`None` reads all);
/// `edge_keys` names the frontmatter keys whose values yield edges, and an empty
/// list means the graph emits none. The fragment carries edges plus a node per
/// file whose frontmatter parses to an object.
///
/// `findings` collects what the parser recognized and could not read. These are
/// findings rather than graph content because they are about a file's absence
/// from the graph, which the graph itself cannot express: a file with a block
/// nothing could read and a file with no block at all are the same shape once
/// built. For the same reason it collects `missing-key`: each file in scope
/// that lacks one of `required_keys`, which a file with no block does entirely.
pub fn build(
    label: &str,
    texts: &[(String, String)],
    filter: Option<GlobSet>,
    edge_keys: Vec<String>,
    required_keys: &[String],
    findings: &mut Vec<Finding>,
) -> Graph {
    let parser = FrontmatterParser {
        file_filter: filter,
        edge_keys,
    };
    let mut graph = Graph::labeled(label);

    for (path, content) in texts {
        if !parser.matches(path) {
            continue;
        }
        let result = parser.parse(path, content);
        // A block nothing could read is reported as that; listing every key it
        // lacks too would restate one defect as many.
        let unreadable = result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.rule == UNREADABLE_FRONTMATTER);

        let block = match result.metadata {
            Some(serde_json::Value::Object(block)) => Some(block),
            _ => None,
        };
        if !unreadable && let Some(message) = missing_keys(block.as_ref(), required_keys) {
            findings.push(Finding::warn(
                MISSING_KEY,
                path.clone(),
                vec![format!("@{label}")],
                message,
            ));
        }
        if let Some(block) = block {
            graph.set_node(path.clone(), Node::new(block));
        }

        for edge in link_edges(path, &result.links, LinkPolicy::Declared) {
            graph.add_edge(edge);
        }

        for diagnostic in result.diagnostics {
            let mut finding = Finding::warn(
                diagnostic.rule,
                path.clone(),
                vec![format!("@{label}")],
                diagnostic.message,
            );
            if let Some(line) = diagnostic.line {
                finding = finding.with_lines(vec![line]);
            }
            findings.push(finding);
        }
    }

    graph.sort_edges();
    graph
}

pub const MISSING_KEY: &str = "missing-key";

/// Name each required key `block` lacks, in declared order, or `None` when it
/// has them all. A null or empty value counts as missing: it records that
/// nothing was written, and the message says which keys are present but empty.
fn missing_keys(
    block: Option<&serde_json::Map<String, serde_json::Value>>,
    required_keys: &[String],
) -> Option<String> {
    use serde_json::Value;
    let missing: Vec<String> = required_keys
        .iter()
        .filter_map(|key| match block.and_then(|block| block.get(key)) {
            None => Some(format!("`{key}`")),
            Some(Value::Null) => Some(format!("`{key}` (empty)")),
            Some(Value::String(text)) if text.is_empty() => Some(format!("`{key}` (empty)")),
            Some(Value::Array(items)) if items.is_empty() => Some(format!("`{key}` (empty)")),
            Some(Value::Object(map)) if map.is_empty() => Some(format!("`{key}` (empty)")),
            Some(_) => None,
        })
        .collect();
    if missing.is_empty() {
        return None;
    }
    let noun = if missing.len() == 1 { "key" } else { "keys" };
    Some(format!("lacks required {noun} {}", missing.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(p, c)| (p.to_string(), c.to_string()))
            .collect()
    }

    #[test]
    fn emits_metadata_and_edges() {
        let t = texts(&[(
            "analysis.md",
            "---\ntitle: Analysis\nstatus: draft\nsources:\n  - ./data/notes.md\n---\n\n# Body\n",
        )]);
        let graph = build(
            "frontmatter",
            &t,
            None,
            vec!["sources".to_string()],
            &[],
            &mut Vec::new(),
        );
        assert_eq!(graph.label.as_deref(), Some("frontmatter"));

        let meta = &graph.nodes["analysis.md"].metadata;
        assert_eq!(meta["title"], serde_json::json!("Analysis"));
        assert_eq!(meta["status"], serde_json::json!("draft"));

        let targets: Vec<&str> = graph.edges.iter().map(|e| e.target.as_str()).collect();
        assert_eq!(targets, vec!["data/notes.md"]);
    }

    #[test]
    fn no_node_without_frontmatter() {
        let t = texts(&[("plain.md", "# Just a heading\n")]);
        let graph = build(
            "frontmatter",
            &t,
            None,
            vec!["sources".to_string()],
            &[],
            &mut Vec::new(),
        );
        assert!(graph.nodes.is_empty());
        assert!(graph.edges.is_empty());
    }

    fn missing(path: &str, content: &str) -> Vec<Finding> {
        let mut findings = Vec::new();
        build(
            "tasks",
            &texts(&[(path, content)]),
            None,
            Vec::new(),
            &["title".to_string(), "status".to_string()],
            &mut findings,
        );
        findings
            .into_iter()
            .filter(|finding| finding.name == MISSING_KEY)
            .collect()
    }

    #[test]
    fn a_file_with_every_required_key_is_quiet() {
        assert!(missing("a.md", "---\ntitle: A\nstatus: open\n---\n").is_empty());
        // Any value that is not empty counts, whatever its type.
        assert!(missing("a.md", "---\ntitle: 0\nstatus: false\n---\n").is_empty());
    }

    #[test]
    fn each_absent_key_is_named_in_declared_order() {
        let findings = missing("a.md", "---\nother: x\n---\n");
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].subject, "a.md");
        assert_eq!(findings[0].graphs, vec!["@tasks".to_string()]);
        assert_eq!(findings[0].message, "lacks required keys `title`, `status`");
    }

    #[test]
    fn a_file_with_no_block_lacks_every_key() {
        for content in ["# Just a heading\n", "---\n---\n# Empty block\n"] {
            let findings = missing("a.md", content);
            assert_eq!(findings.len(), 1, "{content:?}");
            assert_eq!(findings[0].message, "lacks required keys `title`, `status`");
        }
    }

    #[test]
    fn a_null_or_empty_value_counts_as_missing() {
        for value in ["", " ~", " null", " \"\"", " []", " {}"] {
            let findings = missing("a.md", &format!("---\ntitle:{value}\nstatus: open\n---\n"));
            assert_eq!(findings.len(), 1, "{value:?}");
            assert_eq!(
                findings[0].message, "lacks required key `title` (empty)",
                "{value:?}"
            );
        }
    }

    #[test]
    fn an_unreadable_block_is_reported_only_as_unreadable() {
        let mut findings = Vec::new();
        build(
            "tasks",
            &texts(&[("a.md", "---\ntitle: `x`\n---\n")]),
            None,
            Vec::new(),
            &["title".to_string()],
            &mut findings,
        );
        let names: Vec<&str> = findings.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec![UNREADABLE_FRONTMATTER]);
    }
}

//! The key-set rules over a frontmatter graph's scope, read from the composed
//! graph's metadata.
//!
//! - `missing-key`: a file lacks one of the graph's `required_keys`. Only the
//!   key's presence is checked: a key with any value, null or empty included,
//!   passes. What a value may hold is a separate question.
//! - `unknown-key`: a file declares a top-level key outside the graph's closed
//!   set, which `allowed_keys` makes: the required keys plus the allowed ones.

use serde_json::{Map, Value};

use crate::config::{Config, GraphConfig, compile_globs};
use crate::diagnostic::Finding;
use crate::model::{Graph, namespace};

pub const MISSING_KEY: &str = "missing-key";
pub const UNKNOWN_KEY: &str = "unknown-key";

/// Check every file node each graph's `files` globs match. A file whose block
/// the graph read carries it under the graph's namespace; any other file,
/// one with no block included, carries no keys at all. Where a read failure on
/// the same file explains the missing keys, `apply_policy` lets it stand in. A
/// block that could not be read carries no keys, so it declares none unknown.
pub fn evaluate(graph: &Graph, config: &Config) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (name, graph_config) in &config.graphs {
        if graph_config.required_keys.is_empty() && graph_config.allowed_keys.is_none() {
            continue;
        }
        let namespace = namespace(name);
        let scope = compile_globs(&graph_config.files)
            .expect("graph globs compile when the graph is built, before any rule runs");
        let closed = closed_set(graph_config);

        for (path, node) in &graph.nodes {
            if node.fs_type() != Some("file")
                || scope.as_ref().is_some_and(|scope| !scope.is_match(path))
            {
                continue;
            }
            let block = node.metadata.get(&namespace).and_then(Value::as_object);
            if let Some(missing) = missing_keys(block, &graph_config.required_keys) {
                findings.push(Finding::warn(
                    MISSING_KEY,
                    path,
                    vec![namespace.clone()],
                    format!("lacks {missing}, required by {namespace}"),
                ));
            }
            if let (Some(closed), Some(block)) = (&closed, block)
                && let Some(unknown) = unknown_keys(block, closed)
            {
                let allowed = if closed.is_empty() {
                    "no keys".to_string()
                } else {
                    quoted(closed.iter().copied())
                };
                findings.push(Finding::warn(
                    UNKNOWN_KEY,
                    path,
                    vec![namespace.clone()],
                    format!(
                        "declares {unknown}, which {namespace} does not allow; it allows {allowed}"
                    ),
                ));
            }
        }
    }
    findings
}

/// The keys a file in a closed graph may declare, in declared order: the
/// required keys, then each allowed key not already required. `None` when the
/// graph declares no `allowed_keys`, so any key is allowed.
fn closed_set(graph_config: &GraphConfig) -> Option<Vec<&str>> {
    let allowed = graph_config.allowed_keys.as_ref()?;
    let mut keys: Vec<&str> = graph_config
        .required_keys
        .iter()
        .map(String::as_str)
        .collect();
    for key in allowed {
        if !keys.contains(&key.as_str()) {
            keys.push(key);
        }
    }
    Some(keys)
}

/// Name each required key `block` lacks, in declared order, or `None` when it
/// has them all.
fn missing_keys(block: Option<&Map<String, Value>>, required_keys: &[String]) -> Option<String> {
    let missing: Vec<&str> = required_keys
        .iter()
        .filter(|key| !block.is_some_and(|block| block.contains_key(key.as_str())))
        .map(String::as_str)
        .collect();
    (!missing.is_empty()).then(|| quoted(missing.into_iter()))
}

/// Name each key `block` declares outside `closed`, in the metadata's order,
/// which is sorted rather than the file's, or `None` when every key is allowed.
fn unknown_keys(block: &Map<String, Value>, closed: &[&str]) -> Option<String> {
    let unknown: Vec<&str> = block
        .keys()
        .map(String::as_str)
        .filter(|key| !closed.contains(key))
        .collect();
    (!unknown.is_empty()).then(|| quoted(unknown.into_iter()))
}

/// Join key names for a message, each in backticks. A name that is empty or
/// holds a backtick is written as a JSON string instead, so ``"a`, `b"``, one
/// key, never reads as the two keys `a` and `b`.
fn quoted<'a>(keys: impl Iterator<Item = &'a str>) -> String {
    keys.map(|key| {
        if key.is_empty() || key.contains('`') {
            serde_json::to_string(key).expect("a string serializes")
        } else {
            format!("`{key}`")
        }
    })
    .collect::<Vec<_>>()
    .join(", ")
}

#[cfg(test)]
mod tests {
    use super::{missing_keys, quoted};

    #[test]
    fn a_key_holding_a_backtick_cannot_read_as_two_keys() {
        assert_eq!(quoted(["a`, `b"].into_iter()), r#""a`, `b""#);
        assert_eq!(quoted(["a", "b"].into_iter()), "`a`, `b`");
        assert_eq!(quoted([""].into_iter()), r#""""#);
    }

    #[test]
    fn missing_key_names_quote_a_backtick_the_same_way() {
        let required = ["x`y".to_string(), "z".to_string()];
        assert_eq!(
            missing_keys(None, &required).as_deref(),
            Some(r#""x`y", `z`"#)
        );
    }
}

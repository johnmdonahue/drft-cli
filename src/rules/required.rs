//! `missing-key`: each file in a frontmatter graph's scope that lacks one of the
//! graph's `required_keys`, read from the composed graph's metadata.

use serde_json::{Map, Value};

use crate::config::{Config, compile_globs};
use crate::diagnostic::Finding;
use crate::model::{Graph, namespace};

pub const MISSING_KEY: &str = "missing-key";

/// Check every file node each graph's `files` globs match. A file whose block
/// the graph read carries it under the graph's namespace; any other file,
/// one with no block included, carries no keys at all. Where a read failure on
/// the same file explains the missing keys, `apply_policy` lets it stand in.
pub fn evaluate(graph: &Graph, config: &Config) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (name, graph_config) in &config.graphs {
        if graph_config.required_keys.is_empty() {
            continue;
        }
        let namespace = namespace(name);
        let scope = compile_globs(&graph_config.files)
            .expect("graph globs compile when the graph is built, before any rule runs");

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
        }
    }
    findings
}

/// Name each required key `block` lacks, in declared order, or `None` when it
/// has them all. A null or empty value counts as missing, because it records
/// that nothing was written; such a key is marked `(empty)`.
fn missing_keys(block: Option<&Map<String, Value>>, required_keys: &[String]) -> Option<String> {
    let missing: Vec<String> = required_keys
        .iter()
        .filter_map(|key| match block.and_then(|block| block.get(key)) {
            None => Some(format!("`{key}`")),
            Some(value) if is_empty(value) => Some(format!("`{key}` (empty)")),
            Some(_) => None,
        })
        .collect();
    (!missing.is_empty()).then(|| missing.join(", "))
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        Value::Bool(_) | Value::Number(_) => false,
    }
}

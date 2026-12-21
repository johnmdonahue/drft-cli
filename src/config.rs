use crate::hints::Hint;
use anyhow::{Context, Result};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// Refuse a config glob that starts with `!`. The glob library reads the `!` as
/// a literal character, so the pattern matches only paths that begin with one,
/// while an author who knows `.gitignore` means negation. Loading it would
/// silently lose what the `!` was meant to do. CLI selectors do not pass
/// through here: this guards the lists a config declares, not every glob.
fn reject_negated(source: &str, key: &str, patterns: &[String], remedy: Remedy) -> Result<()> {
    if let Some(pattern) = patterns.iter().find(|pattern| pattern.starts_with('!')) {
        let remedy = match remedy {
            Remedy::Files { has_ignore } => files_remedy(&pattern[1..], has_ignore),
            Remedy::Ignore => {
                "Write the patterns so they match only the paths to exclude.".to_string()
            }
        };
        anyhow::bail!(
            "{source}: `{key}` names \"{pattern}\", but drft globs have no negation: a leading `!` is a literal character, so the pattern matches only paths that start with `!`. {remedy}"
        );
    }
    Ok(())
}

/// What to write instead of a negated `files` pattern. The author most likely
/// meant to exclude what follows the `!`, and the top-level `ignore` is the
/// config key that removes paths from every graph, so the remedy names an entry
/// for it. It suggests an entry only for a plain path glob: path segments of
/// letters, digits, `-`, `_`, `.`, and `*`, none of them `.` or `..`. That keeps
/// the entry valid as TOML and inside a backtick span, keeps it a glob, and
/// keeps it a root-relative path the walk can match; anything else gets the
/// general advice rather than an entry that would need its own review. The walk
/// skips a matched directory without pruning beneath it, so `archive/` becomes
/// `archive/**`, and a suggestion not ending in `/**` carries a reminder, since
/// a bare `archive` cannot be told from a file name.
fn files_remedy(rest: &str, has_ignore: bool) -> String {
    let keep = "to drop them from this graph only, list the paths it keeps instead";
    let body = rest.strip_suffix('/').unwrap_or(rest);
    let usable = !body.is_empty()
        && body.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && segment
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.*".contains(c))
        });
    if !usable {
        return format!(
            "To drop paths from every graph, name them in the top-level `ignore`; {keep}."
        );
    }
    let glob = if rest.ends_with('/') {
        format!("{rest}**")
    } else {
        rest.to_string()
    };
    let directory = if glob.ends_with("/**") {
        ""
    } else {
        " A pattern naming a directory needs `/**` to cover the files beneath it."
    };
    let quoted = toml::Value::String(glob).to_string();
    let entry = if has_ignore {
        format!("add {quoted} to the top-level `ignore`")
    } else {
        format!("add `ignore = [{quoted}]` at the top level, above any `[table]` header")
    };
    format!("To drop those paths from every graph, {entry}; {keep}.{directory}")
}

/// Which list a negated pattern sat in, which decides what to write instead.
#[derive(Clone, Copy)]
enum Remedy {
    /// A graph's `files`: the author meant to exclude, so point at `ignore`,
    /// which the config may already declare.
    Files { has_ignore: bool },
    /// An `ignore` list: the author meant to keep, so narrow the patterns.
    Ignore,
}

/// Compile a list of glob patterns into a GlobSet. Returns None if patterns is
/// empty. Uses `literal_separator` so `*` matches a single path component and
/// `**` matches across directory boundaries.
pub fn compile_globs(patterns: &[String]) -> Result<Option<GlobSet>> {
    if patterns.is_empty() {
        return Ok(None);
    }
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        builder.add(GlobBuilder::new(pattern).literal_separator(true).build()?);
    }
    Ok(Some(builder.build()?))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleSeverity {
    Error,
    Warn,
    Off,
}

// ── Graph config ───────────────────────────────────────────────

/// A configured graph: a file scope and the parser that interprets it. v0.8
/// ships the `markdown` and `frontmatter` parsers. `fs` is the implicit base
/// graph (a provider, not a parser) and is not configured here.
#[derive(Debug, Clone)]
pub struct GraphConfig {
    pub files: Vec<String>,
    pub parser: String,
    /// `frontmatter` only: the keys whose values yield edges. Empty means the
    /// graph emits none — a supported shape, since a frontmatter graph may exist
    /// purely to seed node metadata.
    pub edge_keys: Vec<String>,
    /// `frontmatter` only: the top-level keys every file in scope must carry,
    /// checked by `missing-key`. Empty means nothing is required.
    pub required_keys: Vec<String>,
    /// `frontmatter` only: with `required_keys`, the closed set of top-level
    /// keys a file in scope may declare, checked by `unknown-key`. `None` means
    /// any key is allowed; empty means only the required keys are.
    pub allowed_keys: Option<Vec<String>>,
}

/// `deny_unknown_fields` so a key the parser does not support is a hard error
/// rather than a silent discard. A graph table that parses is read as a graph
/// that works — a speculative `edge_keys = [...]` must not exit 0 doing nothing.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawGraph {
    files: Option<Vec<String>>,
    parser: String,
    edge_keys: Option<Vec<String>>,
    required_keys: Option<Vec<String>>,
    allowed_keys: Option<Vec<String>>,
}

// ── Rule config ────────────────────────────────────────────────

/// Per-rule configuration: a severity and a list of ignore globs matched against
/// the finding's subject path.
#[derive(Debug, Clone)]
pub struct RuleConfig {
    pub severity: RuleSeverity,
    ignore_compiled: Option<GlobSet>,
}

impl RuleConfig {
    fn new(severity: RuleSeverity, ignore: Vec<String>) -> Result<Self> {
        let ignore_compiled = compile_globs(&ignore).context("failed to compile ignore globs")?;
        Ok(Self {
            severity,
            ignore_compiled,
        })
    }

    pub fn is_path_ignored(&self, path: &str) -> bool {
        self.ignore_compiled
            .as_ref()
            .is_some_and(|set| set.is_match(path))
    }
}

/// Serde helper: a rule is either a bare severity (`stale-node = "error"`) or a
/// table (`[rules.stale-node]` with `severity` and `ignore`).
///
/// The table variant cannot use `deny_unknown_fields` — an untagged enum reports
/// a rejected variant as "data did not match any variant", which names neither
/// the bad key nor the known set. Capturing the leftovers instead lets `load`
/// raise the same precise error the graph tables give.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawRuleValue {
    Severity(RuleSeverity),
    Table {
        #[serde(default = "default_warn")]
        severity: RuleSeverity,
        #[serde(default)]
        ignore: Vec<String>,
        #[serde(flatten)]
        unknown: BTreeMap<String, toml::Value>,
    },
}

/// Fields a `[rules.*]` table accepts, for the unknown-key error.
const RULE_TABLE_FIELDS: &str = "`severity` or `ignore`";

fn default_warn() -> RuleSeverity {
    RuleSeverity::Warn
}

/// Serde helper for the `[rules]` table: a global `ignore` applied to every rule,
/// plus the per-rule entries (`stale-node = "error"`, `[rules.detached-node]`, …)
/// captured by flatten. `ignore` is therefore a reserved key under `[rules]`.
#[derive(Debug, Deserialize, Default)]
struct RawRules {
    #[serde(default)]
    ignore: Vec<String>,
    #[serde(flatten)]
    rules: HashMap<String, RawRuleValue>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawUsage {
    #[serde(default)]
    enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExperimental {
    usage: Option<RawUsage>,
}

// ── Config ─────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct Config {
    /// Glob patterns the `fs` walk removes from the graph (also respects
    /// `.gitignore`).
    pub ignore: Vec<String>,
    /// Configured graphs, keyed by name. `fs` is implicit and always built.
    pub graphs: BTreeMap<String, GraphConfig>,
    pub rules: HashMap<String, RuleConfig>,
    /// Whether experimental local usage collection was explicitly enabled.
    pub usage_enabled: bool,
    /// BLAKE3 fingerprint of the exact config bytes, present only when usage is enabled.
    pub usage_config_fingerprint: Option<crate::usage::event::ConfigFingerprint>,
    /// Globs from `[rules].ignore` — subjects suppressed across *every* rule
    /// (configured or not), unioned with each rule's own `ignore`. Unlike the
    /// top-level `ignore`, the paths stay in the graph; only findings are dropped.
    rule_ignore: Option<GlobSet>,
    /// Advisories raised while loading — a misspelled rule name, say. Carried on
    /// the config rather than printed at the point of discovery so the caller
    /// decides where they land: stderr in text, the result document in JSON.
    pub hints: Vec<Hint>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct RawConfig {
    ignore: Option<Vec<String>>,
    graphs: Option<HashMap<String, RawGraph>>,
    rules: Option<RawRules>,
    experimental: Option<RawExperimental>,
}

/// Names of all built-in rules (for the `unknown-rule` hint).
const BUILTIN_RULES: &[&str] = &[
    "stale-node",
    "stale-edge",
    "new-edge",
    "removed-edge",
    "removed-node",
    "unresolved-edge",
    "unresolved-fragment",
    "detached-node",
    "unlocked-node",
    "no-baseline",
    "unreadable-frontmatter",
    "unreadable-text",
    "missing-key",
    "unknown-key",
];

/// Parsers a graph may declare. `fs` is the implicit base graph (a provider, not
/// a parser) and is intentionally absent — `parser = "fs"` is rejected.
const KNOWN_PARSERS: &[&str] = &["markdown", "frontmatter"];

/// Parsers that publish the `#fragment` addresses a file answers to. Metadata
/// from any other graph — frontmatter especially, which is the author's own
/// YAML — is not a claim about what a file can be cited by.
const PARSERS_WITH_ANCHORS: &[&str] = &["markdown"];

/// Parsers that accept `edge_keys`, `required_keys`, and `allowed_keys`. Markdown has no keyed
/// structure to scope.
const PARSERS_WITH_KEYS: &[&str] = &["frontmatter"];

/// Graph names reserved for drft's implicit graphs. Declaring one would collide
/// with the core `@fs` namespace at compose and overwrite its `type`/`hash`.
const RESERVED_GRAPH_NAMES: &[&str] = &["fs"];

/// A graph's `files` scope defaults to markdown when omitted.
const DEFAULT_FILES: &str = "**/*.md";

impl Config {
    /// The base config: no graphs (the project config declares the full set), no
    /// ignores, every rule at `warn`. `fs` is always built regardless.
    pub fn defaults() -> Self {
        Config {
            ignore: Vec::new(),
            graphs: BTreeMap::new(),
            rules: HashMap::new(),
            usage_enabled: false,
            usage_config_fingerprint: None,
            rule_ignore: None,
            hints: Vec::new(),
        }
    }

    /// The `@<graph>` namespaces whose parser publishes anchors — the ones a
    /// fragment may be checked against.
    pub fn anchor_namespaces(&self) -> Vec<String> {
        self.graphs
            .iter()
            .filter(|(_, graph)| PARSERS_WITH_ANCHORS.contains(&graph.parser.as_str()))
            .map(|(name, _)| crate::model::namespace(name))
            .collect()
    }

    /// Load the project configuration, `.drft/config.toml` directly under
    /// `root`. Nothing above `root` is read. Only this source can opt into
    /// usage collection.
    pub fn load(root: &Path) -> Result<Self> {
        crate::layout::reject_legacy(root)?;
        // The first read of project state for every command that reads any, so
        // a refused lockfile link wins over a missing configuration.
        crate::layout::reject_symlinked_lock(root)?;
        let config_path = crate::layout::config_path(root);
        if !crate::layout::current_config_exists(root)? {
            anyhow::bail!(
                "no .drft/config.toml in {}; drft reads it only from the start directory (the working directory, or -C). Run drft from the project root, with paths relative to it; if this directory is the project root, run `drft init`. To read this directory without project state, name a configuration with --config",
                root.display()
            );
        }

        let content = std::fs::read_to_string(&config_path)
            .with_context(|| format!("failed to read {}", config_path.display()))?;
        let parsed = Self::parse(&content, &config_path.display().to_string())?;
        let mut config = parsed.config;
        if parsed.usage_enabled {
            config.usage_enabled = true;
            config.usage_config_fingerprint = Some(
                crate::usage::event::ConfigFingerprint::from_parsed_bytes(content.as_bytes()),
            );
        }
        Ok(config)
    }

    /// Parse a configuration the caller named with `--config`. `source` names it
    /// in errors: the path as given, or `<stdin>`.
    ///
    /// Such a run keeps no baseline, so two parts of the language configure
    /// nothing here. An `[experimental.usage]` section cannot opt in, and a
    /// history rule promoted to `error` can never fire. Both raise a hint rather
    /// than an error: the same file is valid as a project configuration, and a
    /// spec shared between the two modes should not have to be edited to load.
    pub fn from_explicit(content: &str, source: &str) -> Result<Self> {
        let parsed = Self::parse(content, source)?;
        let mut config = parsed.config;
        if parsed.usage_section {
            config.hints.push(
                Hint::new(
                    "inert-usage-section",
                    "a configuration named with --config cannot opt into usage collection, so this section has no effect",
                )
                .at("experimental.usage")
                .with_next(
                    "remove it, or enable usage in a project's discovered .drft/config.toml",
                ),
            );
        }
        for rule in crate::rules::staleness::RULES {
            if config.rule_severity(rule) == RuleSeverity::Error {
                config.hints.push(
                    Hint::new(
                        "inert-history-rule",
                        "a run with --config keeps no baseline, so this rule never fires and cannot fail the run",
                    )
                    .at(format!("rules.{rule}"))
                    .with_next(
                        "gate on it from a project's discovered .drft/config.toml, without --config",
                    ),
                );
            }
        }
        Ok(config)
    }

    /// Whether this configuration asks to fail when no baseline exists, which a
    /// run with `--config` can never satisfy.
    pub fn requires_baseline(&self) -> bool {
        self.rule_severity("no-baseline") == RuleSeverity::Error
    }

    fn rule_severity(&self, rule: &str) -> RuleSeverity {
        self.rules
            .get(rule)
            .map_or(RuleSeverity::Warn, |rule| rule.severity)
    }

    /// The one parser behind every configuration source. `source` names the
    /// input in errors.
    fn parse(content: &str, source: &str) -> Result<Parsed> {
        let raw: RawConfig =
            toml::from_str(content).with_context(|| format!("failed to parse {source}"))?;
        let usage = raw
            .experimental
            .as_ref()
            .and_then(|experimental| experimental.usage.as_ref());
        let usage_section = usage.is_some();
        let usage_enabled = usage.is_some_and(|usage| usage.enabled);

        let mut config = Self::defaults();

        let has_ignore = raw.ignore.is_some();
        if let Some(ignore) = raw.ignore {
            reject_negated(source, "ignore", &ignore, Remedy::Ignore)?;
            config.ignore = ignore;
        }

        // The project config declares the full graph set — there are no defaults.
        if let Some(raw_graphs) = raw.graphs {
            for (name, raw) in raw_graphs {
                crate::model::validate_label(&name)
                    .map_err(|e| anyhow::anyhow!("invalid graph name in {source}: {e}"))?;
                if RESERVED_GRAPH_NAMES.contains(&name.as_str()) {
                    anyhow::bail!("graph name \"{name}\" is reserved (the implicit base graph)");
                }
                if !KNOWN_PARSERS.contains(&raw.parser.as_str()) {
                    anyhow::bail!(
                        "unknown parser \"{}\" for graph \"{name}\" (known: {})",
                        raw.parser,
                        KNOWN_PARSERS.join(", ")
                    );
                }
                // `edge_keys` and the key sets scope a keyed structure; only
                // the frontmatter parser has one. Accepting any of them elsewhere would
                // reintroduce exactly the silent no-op that made `edge_keys`
                // unfindable in the first place (#71).
                for (field, declared) in [
                    ("edge_keys", raw.edge_keys.is_some()),
                    ("required_keys", raw.required_keys.is_some()),
                    ("allowed_keys", raw.allowed_keys.is_some()),
                ] {
                    if declared && !PARSERS_WITH_KEYS.contains(&raw.parser.as_str()) {
                        anyhow::bail!(
                            "`{field}` is not supported by the \"{}\" parser in graph \"{name}\" (supported: {})",
                            raw.parser,
                            PARSERS_WITH_KEYS.join(", ")
                        );
                    }
                }
                // An empty name is a slip rather than a key an author means to
                // require or allow, and a repeat within one list is a slip too:
                // a repeated required key would be reported missing twice. A key
                // both required and allowed is not a slip, since listing the
                // whole set under `allowed_keys` reads naturally.
                for (field, keys) in [
                    ("required_keys", &raw.required_keys),
                    ("allowed_keys", &raw.allowed_keys),
                ] {
                    for (index, key) in keys.iter().flatten().enumerate() {
                        if key.is_empty() {
                            anyhow::bail!("`{field}` in graph \"{name}\" names an empty key");
                        }
                        if keys
                            .as_deref()
                            .is_some_and(|keys| keys[..index].contains(key))
                        {
                            anyhow::bail!("`{field}` in graph \"{name}\" names \"{key}\" twice");
                        }
                    }
                }
                let required_keys = raw.required_keys.unwrap_or_default();
                if let Some(files) = &raw.files {
                    // An empty list names no file, so the graph could parse
                    // nothing; read as "no filter" it would parse every file
                    // instead. Neither is a graph an author means to declare.
                    if files.is_empty() {
                        anyhow::bail!(
                            "{source}: `graphs.{name}.files` is empty, so the graph would parse no file. List the globs it should read (`[\"**\"]` reads every file), or omit `files` to read `{DEFAULT_FILES}`."
                        );
                    }
                    reject_negated(
                        source,
                        &format!("graphs.{name}.files"),
                        files,
                        Remedy::Files { has_ignore },
                    )?;
                }
                config.graphs.insert(
                    name,
                    GraphConfig {
                        files: raw.files.unwrap_or_else(|| vec![DEFAULT_FILES.to_string()]),
                        parser: raw.parser,
                        edge_keys: raw.edge_keys.unwrap_or_default(),
                        required_keys,
                        allowed_keys: raw.allowed_keys,
                    },
                );
            }
        }

        if let Some(raw_rules) = raw.rules {
            // The global rule-ignore applies to every rule, including ones with
            // no explicit entry below.
            reject_negated(source, "rules.ignore", &raw_rules.ignore, Remedy::Ignore)?;
            config.rule_ignore = compile_globs(&raw_rules.ignore)
                .context("failed to compile [rules].ignore globs")?;
            for (name, value) in raw_rules.rules {
                let rule_config = match value {
                    RawRuleValue::Severity(severity) => RuleConfig::new(severity, Vec::new())?,
                    RawRuleValue::Table {
                        severity,
                        ignore,
                        unknown,
                    } => {
                        // Raised after parsing, so it carries the config path the
                        // serde-level errors get from the `failed to parse` context.
                        if let Some(key) = unknown.keys().next() {
                            anyhow::bail!(
                                "failed to parse {source}: unknown field `{key}` in rules.{name}, expected {RULE_TABLE_FIELDS}"
                            );
                        }
                        reject_negated(
                            source,
                            &format!("rules.{name}.ignore"),
                            &ignore,
                            Remedy::Ignore,
                        )?;
                        RuleConfig::new(severity, ignore)
                            .with_context(|| format!("invalid globs in rules.{name}"))?
                    }
                };
                if !BUILTIN_RULES.contains(&name.as_str()) {
                    config.hints.push(
                        Hint::new(
                            "unknown-rule",
                            "not a built-in rule, so this severity configures nothing",
                        )
                        .at(format!("rules.{name}"))
                        .with_next(format!(
                            "correct the spelling or remove it — built-in rules are {}",
                            BUILTIN_RULES.join(", ")
                        )),
                    );
                }
                config.rules.insert(name, rule_config);
            }
        }

        Ok(Parsed {
            config,
            usage_section,
            usage_enabled,
        })
    }

    /// Glob patterns the `fs` walk removes from the graph.
    pub fn ignore_patterns(&self) -> &[String] {
        &self.ignore
    }

    /// Whether `path` is ignored for `rule`.
    pub fn is_rule_ignored(&self, rule: &str, path: &str) -> bool {
        self.rule_ignore
            .as_ref()
            .is_some_and(|set| set.is_match(path))
            || self
                .rules
                .get(rule)
                .is_some_and(|r| r.is_path_ignored(path))
    }
}

/// A parsed configuration, before its source decides what the usage section
/// means.
struct Parsed {
    config: Config,
    usage_section: bool,
    usage_enabled: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn config_path(root: &Path) -> std::path::PathBuf {
        std::fs::create_dir_all(crate::layout::state_dir(root)).unwrap();
        crate::layout::config_path(root)
    }

    #[test]
    fn errors_when_no_config() {
        let dir = TempDir::new().unwrap();
        let result = Config::load(dir.path());
        assert!(result.is_err());
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("no .drft/config.toml in")
        );
    }

    #[test]
    fn defaults_have_no_graphs() {
        // No runtime defaults — the project config declares the full set.
        assert!(Config::defaults().graphs.is_empty());
        assert!(!Config::defaults().usage_enabled);
        assert!(Config::defaults().usage_config_fingerprint.is_none());
    }

    #[test]
    fn usage_is_disabled_when_setting_is_absent_or_false() {
        for contents in [
            "",
            "[experimental]\n",
            "[experimental.usage]\n",
            "[experimental.usage]\nenabled = false\n",
        ] {
            let dir = TempDir::new().unwrap();
            fs::write(config_path(dir.path()), contents).unwrap();
            let config = Config::load(dir.path()).unwrap();
            assert!(!config.usage_enabled, "contents: {contents:?}");
            assert!(config.usage_config_fingerprint.is_none());
        }
    }

    #[test]
    fn usage_enabled_fingerprints_exact_config_bytes() {
        // Comments, CRLFs, and trailing whitespace are part of the exact parsed
        // input and therefore part of the fingerprint.
        let contents = b"# opt in\r\n[experimental.usage]\r\nenabled = true\r\n \r\n";
        let dir = TempDir::new().unwrap();
        let path = config_path(dir.path());
        fs::write(&path, contents).unwrap();
        let config = Config::load(dir.path()).unwrap();
        assert!(config.usage_enabled);
        let fingerprint =
            serde_json::to_string(config.usage_config_fingerprint.as_ref().unwrap()).unwrap();
        assert_eq!(
            fingerprint,
            format!("\"b3:{}\"", blake3::hash(contents).to_hex())
        );

        fs::write(&path, "[experimental.usage]\nenabled = false\n").unwrap();
        assert_eq!(
            fingerprint,
            serde_json::to_string(config.usage_config_fingerprint.as_ref().unwrap()).unwrap()
        );
    }

    #[test]
    fn usage_table_rejects_unknown_keys_and_types_even_when_disabled() {
        for contents in [
            "experimental = true\n",
            "experimental = []\n",
            "experimental = { usage = false }\n",
            "[experimental.usage]\nenabled = 1\n",
            "[experimental.usage]\nenabled = []\n",
            "[experimental]\nunknown = true\n",
            "[experimental.usage]\nunknown = true\n",
            "[experimental.usage]\nenabled = \"false\"\n",
            "[experimental.usage]\nenabled = false\nunknown = true\n",
            "[experimental.other]\nenabled = false\n",
            "[experimental.usage.extra]\nenabled = false\n",
        ] {
            let dir = TempDir::new().unwrap();
            fs::write(config_path(dir.path()), contents).unwrap();
            assert!(Config::load(dir.path()).is_err(), "contents: {contents:?}");
        }
    }

    #[test]
    fn invalid_config_cannot_return_enabled_config() {
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[experimental.usage]\nenabled = true\n\n[graphs.bad]\nparser = \"unknown\"\n",
        )
        .unwrap();
        assert!(Config::load(dir.path()).is_err());
    }

    #[test]
    fn loads_ignore() {
        let dir = TempDir::new().unwrap();
        fs::write(config_path(dir.path()), "ignore = [\"target/**\"]\n").unwrap();
        let config = Config::load(dir.path()).unwrap();
        assert_eq!(config.ignore, vec!["target/**"]);
    }

    #[test]
    fn declares_graphs() {
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[graphs.docs]\nparser = \"markdown\"\nfiles = [\"docs/**/*.md\"]\n",
        )
        .unwrap();
        let config = Config::load(dir.path()).unwrap();
        assert_eq!(config.graphs.len(), 1);
        assert_eq!(config.graphs["docs"].parser, "markdown");
        assert_eq!(config.graphs["docs"].files, vec!["docs/**/*.md"]);
    }

    #[test]
    fn files_defaults_to_markdown_when_omitted() {
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[graphs.markdown]\nparser = \"markdown\"\n",
        )
        .unwrap();
        let config = Config::load(dir.path()).unwrap();
        assert_eq!(config.graphs["markdown"].files, vec!["**/*.md"]);
    }

    #[test]
    fn unknown_parser_errors() {
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[graphs.x]\nparser = \"markdwn\"\n",
        )
        .unwrap();
        let err = Config::load(dir.path()).unwrap_err().to_string();
        assert!(err.contains("unknown parser"), "got: {err}");
    }

    #[test]
    fn parser_fs_value_errors() {
        // `fs` is a provider, not a parser, so it's not a valid parser value.
        let dir = TempDir::new().unwrap();
        fs::write(config_path(dir.path()), "[graphs.x]\nparser = \"fs\"\n").unwrap();
        assert!(Config::load(dir.path()).is_err());
    }

    #[test]
    fn reserved_graph_name_fs_errors() {
        // Naming a graph `fs` would clobber the implicit base graph's @fs block.
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[graphs.fs]\nparser = \"markdown\"\n",
        )
        .unwrap();
        let err = Config::load(dir.path()).unwrap_err().to_string();
        assert!(err.contains("reserved"), "got: {err}");
    }

    #[test]
    fn invalid_graph_name_errors() {
        // Leading underscore is reserved.
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[graphs._internal]\nparser = \"markdown\"\n",
        )
        .unwrap();
        assert!(Config::load(dir.path()).is_err());
    }

    #[test]
    fn loads_rule_severity_and_ignore() {
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[rules]\nstale-node = \"error\"\n\n[rules.detached-node]\nignore = [\"README.md\"]\n",
        )
        .unwrap();
        let config = Config::load(dir.path()).unwrap();
        assert_eq!(config.rules["stale-node"].severity, RuleSeverity::Error);
        assert!(config.is_rule_ignored("detached-node", "README.md"));
        assert!(!config.is_rule_ignored("detached-node", "other.md"));
    }

    #[test]
    fn global_rule_ignore_applies_to_every_rule() {
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[rules]\nignore = [\"vendor/**\"]\n\n[rules.stale-node]\nseverity = \"error\"\n",
        )
        .unwrap();
        let config = Config::load(dir.path()).unwrap();
        // The flattened per-rule entry still parses alongside the global ignore.
        assert_eq!(config.rules["stale-node"].severity, RuleSeverity::Error);
        // Global ignore hits a configured rule and an unconfigured one alike.
        assert!(config.is_rule_ignored("stale-node", "vendor/x.md"));
        assert!(config.is_rule_ignored("unresolved-edge", "vendor/x.md"));
        // It does not touch paths outside the group.
        assert!(!config.is_rule_ignored("stale-node", "yours.md"));
    }

    #[test]
    fn a_negated_glob_is_a_config_error_in_every_list() {
        // A leading `!` reads as negation to anyone who knows `.gitignore`, and
        // as a literal character to the glob library, so it would load and
        // exclude nothing it was meant to. Each list a config declares refuses
        // it, naming itself.
        let cases = [
            (
                "ignore = [\"!keep/**\"]\n",
                "`ignore`",
                "only the paths to exclude",
            ),
            (
                "[graphs.docs]\nparser = \"markdown\"\nfiles = [\"**/*.md\", \"!old/**\"]\n",
                "`graphs.docs.files`",
                "add `ignore = [\"old/**\"]` at the top level",
            ),
            (
                "[rules]\nignore = [\"!keep/**\"]\n",
                "`rules.ignore`",
                "only the paths to exclude",
            ),
            (
                "[rules.detached-node]\nseverity = \"warn\"\nignore = [\"!keep/**\"]\n",
                "`rules.detached-node.ignore`",
                "only the paths to exclude",
            ),
        ];
        for (content, key, remedy) in cases {
            let dir = TempDir::new().unwrap();
            fs::write(config_path(dir.path()), content).unwrap();
            let err = format!("{:#}", Config::load(dir.path()).unwrap_err());
            assert!(err.contains(key), "key not named for {content:?}: {err}");
            let source = format!("{}: ", config_path(dir.path()).display());
            assert!(
                err.contains(&source),
                "source not named for {content:?}: {err}"
            );
            assert!(
                err.contains("\"!"),
                "pattern not named for {content:?}: {err}"
            );
            assert!(
                err.contains(remedy),
                "remedy missing for {content:?}: {err}"
            );
        }
    }

    #[test]
    fn an_empty_files_list_is_a_config_error() {
        // Omitting `files` defaults it to markdown; an explicit empty list is
        // refused rather than read as every file or as none, in a project
        // config and a named one alike.
        let content = "[graphs.docs]\nparser = \"markdown\"\nfiles = []\n";
        let dir = TempDir::new().unwrap();
        fs::write(config_path(dir.path()), content).unwrap();
        let project = format!("{:#}", Config::load(dir.path()).unwrap_err());
        let named = format!(
            "{:#}",
            Config::from_explicit(content, "<stdin>").unwrap_err()
        );
        for (err, source) in [
            (project, config_path(dir.path()).display().to_string()),
            (named, "<stdin>".to_string()),
        ] {
            assert!(
                err.starts_with(&format!("{source}: `graphs.docs.files` is empty")),
                "source or key not named: {err}"
            );
            assert!(
                err.contains("(`[\"**\"]` reads every file), or omit `files` to read `**/*.md`"),
                "remedy missing: {err}"
            );
        }
    }

    #[test]
    fn a_negated_files_pattern_suggests_an_ignore_entry_that_works() {
        // The suggestion is pasted as written, so it has to be valid TOML, fit
        // a config that already has `ignore`, and exclude what the author meant.
        let err = |content: &str| {
            let dir = TempDir::new().unwrap();
            fs::write(config_path(dir.path()), content).unwrap();
            format!("{:#}", Config::load(dir.path()).unwrap_err())
        };
        let graph =
            |files: &str| format!("[graphs.docs]\nparser = \"markdown\"\nfiles = [{files}]\n");

        let existing = err(&format!(
            "ignore = [\"vendor/**\"]\n{}",
            graph("\"!old/**\"")
        ));
        assert!(
            existing.contains("add \"old/**\" to the top-level `ignore`"),
            "an existing ignore must be extended, not redeclared: {existing}"
        );

        // The entry between the backticks, read back the way a pasted line is.
        let suggested = |message: &str| -> String {
            let start = message.find("`ignore = [").expect("an entry is suggested") + 1;
            let end = start + message[start..].find('`').unwrap();
            let value: toml::Table = toml::from_str(&message[start..end]).unwrap();
            value["ignore"][0].as_str().unwrap().to_string()
        };
        assert_eq!(
            suggested(&err(&graph("\"!old/\""))),
            "old/**",
            "a directory must be ignored with its subtree"
        );
        // `old**` stays inside one path segment, so it needs the reminder too.
        for bare in ["\"!old\"", "\"!old**\""] {
            let message = err(&graph(bare));
            assert!(
                message.contains("needs `/**` to cover the files beneath it"),
                "a bare name may be a directory: {message}"
            );
        }
        assert_eq!(suggested(&err(&graph("\"!old\""))), "old");

        // A remainder that is not a plain path glob gets the general advice,
        // not an entry: one that would be refused, fail to compile, match no
        // root-relative path, break TOML or the backtick span, or hide a
        // directory inside an alternation.
        for refused in [
            "\"!\"",
            "\"!!old/**\"",
            "\"![old\"",
            "\"!/old/**\"",
            "\"!docs/../old/*.md\"",
            "'!a\"b/**'",
            "'!draft`copy.md'",
            "\"!{old/,draft.md}\"",
        ] {
            let message = err(&graph(refused));
            assert!(
                !message.contains("`ignore = ["),
                "no entry to suggest for {refused}: {message}"
            );
            assert!(message.contains("top-level `ignore`"), "got: {message}");
        }
    }

    #[test]
    fn a_bang_after_the_first_character_still_loads() {
        // Only a leading `!` reads as negation; `[!x]` is a glob character class.
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "ignore = [\"tmp/[!a]*\"]\n[graphs.docs]\nparser = \"markdown\"\nfiles = [\"docs/[!_]*.md\"]\n",
        )
        .unwrap();
        Config::load(dir.path()).unwrap();
    }

    #[test]
    fn unknown_graph_key_errors() {
        // A key the parser does not support must not parse and do nothing — the
        // near-miss spellings (`fields`, `include_keys`) are the likely case, so
        // the error names the key and the accepted set.
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[graphs.x]\nparser = \"frontmatter\"\ninclude_keys = [\"sources\"]\n",
        )
        .unwrap();
        let err = format!("{:#}", Config::load(dir.path()).unwrap_err());
        assert!(err.contains("unknown field `include_keys`"), "got: {err}");
        assert!(err.contains("files"), "expected set not named: {err}");
    }

    #[test]
    fn frontmatter_graph_accepts_edge_keys() {
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[graphs.fm]\nparser = \"frontmatter\"\nedge_keys = [\"sources\"]\n",
        )
        .unwrap();
        let config = Config::load(dir.path()).unwrap();
        assert_eq!(config.graphs["fm"].edge_keys, vec!["sources".to_string()]);
    }

    #[test]
    fn declaring_edge_keys_raises_no_hint() {
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[graphs.fm]\nparser = \"frontmatter\"\nedge_keys = [\"sources\"]\n",
        )
        .unwrap();
        assert!(Config::load(dir.path()).unwrap().hints.is_empty());
    }

    #[test]
    fn omitting_edge_keys_is_a_metadata_only_graph() {
        // A frontmatter graph may exist purely to seed node metadata, so this
        // loads and tracks no edges. Nothing is reported: the graph is as
        // configured, and the config layer has nothing to say about it.
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[graphs.fm]\nparser = \"frontmatter\"\n",
        )
        .unwrap();
        let config = Config::load(dir.path()).unwrap();
        assert!(config.graphs["fm"].edge_keys.is_empty());
        assert!(config.hints.is_empty(), "got: {:?}", config.hints);
    }

    #[test]
    fn edge_keys_on_markdown_parser_errors() {
        // Markdown has no keyed structure — accepting `edge_keys` there would be
        // the silent no-op this option exists to remove.
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[graphs.md]\nparser = \"markdown\"\nedge_keys = [\"sources\"]\n",
        )
        .unwrap();
        let err = format!("{:#}", Config::load(dir.path()).unwrap_err());
        assert!(
            err.contains("not supported by the \"markdown\" parser"),
            "got: {err}"
        );
    }

    #[test]
    fn key_lists_must_name_distinct_keys() {
        for field in ["required_keys", "allowed_keys"] {
            for (keys, expected) in [
                ("[\"\"]", "names an empty key"),
                ("[\"title\", \"title\"]", "names \"title\" twice"),
            ] {
                let dir = TempDir::new().unwrap();
                fs::write(
                    config_path(dir.path()),
                    format!("[graphs.fm]\nparser = \"frontmatter\"\n{field} = {keys}\n"),
                )
                .unwrap();
                let err = format!("{:#}", Config::load(dir.path()).unwrap_err());
                assert!(
                    err.contains(&format!("`{field}` in graph \"fm\" {expected}")),
                    "got: {err}"
                );
            }
        }
    }

    #[test]
    fn a_key_both_required_and_allowed_loads() {
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[graphs.fm]\nparser = \"frontmatter\"\nrequired_keys = [\"title\"]\nallowed_keys = [\"title\", \"owner\"]\n",
        )
        .unwrap();
        let config = Config::load(dir.path()).unwrap();
        assert_eq!(
            config.graphs["fm"].allowed_keys,
            Some(vec!["title".to_string(), "owner".to_string()])
        );
    }

    #[test]
    fn key_lists_on_markdown_parser_error() {
        for field in ["required_keys", "allowed_keys"] {
            let dir = TempDir::new().unwrap();
            fs::write(
                config_path(dir.path()),
                format!("[graphs.md]\nparser = \"markdown\"\n{field} = [\"title\"]\n"),
            )
            .unwrap();
            let err = format!("{:#}", Config::load(dir.path()).unwrap_err());
            assert!(
                err.contains(&format!(
                    "`{field}` is not supported by the \"markdown\" parser"
                )),
                "got: {err}"
            );
        }
    }

    #[test]
    fn empty_edge_keys_is_the_same_state_as_omitting_it() {
        // An empty set names nowhere to look, which is what omitting the field
        // already means. Treating one as a mistake and the other as a shape would
        // make the config say two things with one meaning.
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[graphs.fm]\nparser = \"frontmatter\"\nedge_keys = []\n",
        )
        .unwrap();
        let config = Config::load(dir.path()).unwrap();
        assert!(config.graphs["fm"].edge_keys.is_empty());
        assert!(config.hints.is_empty(), "got: {:?}", config.hints);
    }

    #[test]
    fn unknown_top_level_key_errors() {
        let dir = TempDir::new().unwrap();
        fs::write(config_path(dir.path()), "ignores = [\"target/**\"]\n").unwrap();
        let err = format!("{:#}", Config::load(dir.path()).unwrap_err());
        assert!(err.contains("unknown field `ignores`"), "got: {err}");
    }

    #[test]
    fn unknown_rule_table_key_errors() {
        // The untagged enum accepts any table (both fields default), so a typo'd
        // key silently parsed as an all-defaults rule before the leftovers were
        // captured. Distinct from an unknown *rule name*, which only warns.
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[rules.stale-node]\nseverty = \"error\"\n",
        )
        .unwrap();
        let err = format!("{:#}", Config::load(dir.path()).unwrap_err());
        assert!(err.contains("unknown field `severty`"), "got: {err}");
        assert!(err.contains("rules.stale-node"), "got: {err}");
    }

    #[test]
    fn known_rule_table_keys_still_parse() {
        // Guard against the flatten capture swallowing the real fields.
        let dir = TempDir::new().unwrap();
        fs::write(
            config_path(dir.path()),
            "[rules.detached-node]\nseverity = \"error\"\nignore = [\"README.md\"]\n",
        )
        .unwrap();
        let config = Config::load(dir.path()).unwrap();
        assert_eq!(config.rules["detached-node"].severity, RuleSeverity::Error);
        assert!(config.is_rule_ignored("detached-node", "README.md"));
    }

    #[test]
    fn invalid_toml_errors() {
        let dir = TempDir::new().unwrap();
        fs::write(config_path(dir.path()), "not valid toml {{{{").unwrap();
        assert!(Config::load(dir.path()).is_err());
    }

    #[test]
    fn unknown_rule_name_becomes_a_hint_on_the_config() {
        let dir = TempDir::new().unwrap();
        std::fs::write(
            config_path(dir.path()),
            "[rules]\nstale-nodes = \"error\"\n",
        )
        .unwrap();
        let config = Config::load(dir.path()).unwrap();
        // The rule still lands in the map — it configures nothing, which is
        // exactly why the silence needs a hint rather than an error.
        assert!(config.rules.contains_key("stale-nodes"));
        let hint = config.hints.first().expect("expected a hint");
        assert_eq!(hint.name, "unknown-rule");
        assert_eq!(hint.locus.as_deref(), Some("rules.stale-nodes"));
    }

    #[test]
    fn a_valid_config_raises_no_hints() {
        let dir = TempDir::new().unwrap();
        std::fs::write(config_path(dir.path()), "[rules]\nstale-node = \"error\"\n").unwrap();
        assert!(Config::load(dir.path()).unwrap().hints.is_empty());
    }
}

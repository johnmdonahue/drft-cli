//! Text parsers: the link/metadata extractors the text builders wrap.
//! `markdown` extracts body links; `frontmatter` extracts YAML frontmatter links
//! and the metadata block.

pub mod frontmatter;
pub mod markdown;
pub mod slug;

/// One link discovered by a parser: its raw target string as it appears in the
/// source, plus the 1-based source line where it occurs (`None` when the parser
/// cannot locate it). The builder handles normalization (fragment stripping,
/// anchor filtering, URI detection) and aggregates lines onto the edge.
#[derive(Debug, Clone)]
pub struct Link {
    pub target: String,
    pub line: Option<usize>,
    /// Where a frontmatter value sits in its block, from the root to the value.
    /// Empty for a body link, which has no key.
    pub key_path: Vec<KeyStep>,
}

/// One step of a frontmatter key path: a mapping key, spelled as the node's
/// metadata spells it, or a sequence index. Serialized untagged, so a path is a
/// JSON array of strings and integers — the form jq's `getpath` takes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum KeyStep {
    Key(String),
    Index(usize),
}

/// Something a parser recognized and could not read, named so a rule can report
/// it. A parser that merely finds nothing produces no diagnostic: the point is
/// the gap between what a file is structured as and what could be taken from it.
#[derive(Debug, Clone)]
pub struct Diagnostic {
    /// The rule this becomes. Must name an entry in the built-in rule list, or
    /// config cannot promote, silence or ignore it like any other rule.
    pub rule: &'static str,
    pub message: String,
    /// 1-based source line, where the parser can place it.
    pub line: Option<usize>,
}

/// Combined output from parsing a single file: links, the anchors it defines,
/// optional metadata, and anything the parser could not read.
#[derive(Debug, Clone, Default)]
pub struct ParseResult {
    pub links: Vec<Link>,
    /// The `#fragment` addresses this file answers to, in document order. Empty
    /// for a parser that defines no addressable sub-file positions.
    pub anchors: Vec<String>,
    /// Structured metadata extracted from the file.
    pub metadata: Option<serde_json::Value>,
    /// What the parser recognized and could not act on. Empty for a clean parse.
    pub diagnostics: Vec<Diagnostic>,
}

/// Trait implemented by the built-in text parsers.
pub trait Parser {
    /// Check whether this parser should run on a given file path.
    fn matches(&self, path: &str) -> bool;
    /// Parse a file's content and return discovered links + optional metadata.
    fn parse(&self, path: &str, content: &str) -> ParseResult;
}

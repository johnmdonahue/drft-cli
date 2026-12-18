---
purpose: the drift and structural findings drft check emits
sources:
  - ../../src/rules/staleness.rs
  - ../../src/rules/structural.rs
  - ../../src/rules/check.rs
  - ../../src/config.rs
  - ../../src/parsers/frontmatter.rs
  - ../../src/builders/frontmatter.rs
  - ../../src/rules/keys.rs
---

# Rules

Most rules are a function over the composed graph: graph in, findings out. `drft check` runs every rule, joins the lockfile for the staleness rules, and emits findings as warnings or errors.

`drft impact` carries the findings that qualify a dependency read, using the same configured severities and subject ignores. Its diagnostic scope and exit policy are described in [impact and missing connections](../reading.md#impact-and-missing-connections).

Configure rules in `.drft/config.toml` under `[rules]`. Every rule has a severity: `"warn"`, `"error"`, or `"off"`. All rules default to `warn`; override to `error` for CI enforcement or `off` to suppress. A finding's `subject` is the implicated path (the source node for edge-level findings). Edge-level findings also report the source `lines` where the link appears, annotating the subject in text output as `subject:line → target`.

```toml
[rules]
stale-node = "error"
stale-edge = "error"
```

## Built-in rules

The rule set is deliberately drift-focused. [`staleness.rs`](../../src/rules/staleness.rs) derives the drift findings by joining the graph to the lockfile; [`structural.rs`](../../src/rules/structural.rs) derives the findings about graph shape; [`keys.rs`](../../src/rules/keys.rs) checks the keys a frontmatter graph requires or allows. The parsers and the graph build raise the `unreadable-*` findings.

| Rule                     | When                                                                         |
| ------------------------ | ---------------------------------------------------------------------------- |
| `stale-node`             | A node's current hash differs from its locked hash                           |
| `stale-edge`             | An edge's locked target hash differs from the target's                       |
| `new-edge`               | A current edge is not in its source's lock entry                             |
| `removed-edge`           | The lockfile has an edge absent from the graph                               |
| `removed-node`           | The lockfile has a node absent from the graph                                |
| `unresolved-edge`        | An edge target has no defining node (URIs excepted)                          |
| `unresolved-fragment`    | A link's `#fragment` names no anchor its target defines                      |
| `detached-node`          | A node has no inbound or outbound edges (directories excepted)               |
| `unlocked-node`          | A lockable node has no lock entry, so it has no baseline                     |
| `no-baseline`            | The lockfile is absent or has no entries, so nothing is checked              |
| `unreadable-frontmatter` | A recognized block cannot be read completely as a YAML mapping               |
| `unreadable-text`        | A matched text file is not valid UTF-8                                       |
| `missing-key`            | A file in a frontmatter graph's scope lacks one of its `required_keys`       |
| `unknown-key`            | A file in a closed frontmatter graph's scope carries a key it does not allow |

**A record without its required keys is reported, not passed.** A frontmatter graph that declares `required_keys` states which top-level keys each file in its scope carries. `missing-key` names each file that lacks one, the keys it lacks, and the graph requiring them. A file with no frontmatter block lacks every key, so it cannot drop out of the collection unnoticed. A key with any value, null or empty included, is present: the rule checks that a key exists, not what it holds. When a file's block cannot be read, or its bytes are not UTF-8, `unreadable-frontmatter` or `unreadable-text` stands in for `missing-key` if it is at least as severe, so a gate on `missing-key` alone still fails. `impact` does not carry `missing-key`, because a missing key says nothing about whether a dependency read is complete. See [the configuration reference](../config.md#graphs) for the declaration.

**A record with a key its graph does not allow is reported, not passed.** A frontmatter graph that declares `allowed_keys` closes its key set to those keys and its `required_keys`. `unknown-key` names each file in scope that carries any other top-level key, the keys it carries, the graph, and the keys the graph allows. Only top-level keys are checked: whatever an allowed key holds, nested keys included, passes. A misspelled or retired key is the usual cause; rename it, or move its value under the key that replaced it, rather than deleting what it held. A file with no block declares nothing, and a block that is not valid YAML or bytes that are not UTF-8 yield no keys, so none of them raises it; the last two raise `unreadable-frontmatter` or `unreadable-text` instead. `impact` does not carry `unknown-key`, for the same reason it does not carry `missing-key`. See [the configuration reference](../config.md#graphs) for the declaration.

**A text graph that cannot decode a matched file reports the file.** The raw bytes remain in the `@fs` graph and keep their byte-for-byte hash, but markdown and frontmatter graphs require valid UTF-8. `unreadable-text` names a file that matches one or more text graphs and says those graphs could not read its edges or metadata. One finding carries every affected graph namespace when their globs overlap. Files outside every text graph stay quiet, so binary assets are not treated as broken text.

The rule does not guess a source encoding: arbitrary invalid bytes cannot reliably distinguish Latin-1, Windows-1252, and other single-byte encodings. Re-save the file as UTF-8, or narrow the text graph's `files` globs if the file is intentional binary content. Like every rule, `unreadable-text` defaults to `warn`, can be promoted to `error`, and supports rule-level ignore globs.

**A block nobody can read is reported, not dropped.** A leading fenced block is frontmatter by its fences alone, so its text is never rendered as content. When the YAML inside it cannot be read completely as a mapping, the file contributes no metadata and no declared edges, and without a finding it looks identical to a file that declares nothing. `unreadable-frontmatter` names the file and its opening line.

A literal NUL inside the recognized block is included: the YAML scanner treats it as end of input, so accepting the parsed prefix would silently discard every key below it. NUL in the document body is outside the block and does not fire this rule.

So is a mapping that names one key twice, at any depth. The YAML library would keep only the last value, and two keys YAML tells apart, such as `1` and `"1"`, would collapse to one name in the metadata. Either way a value the author wrote would vanish. Here the finding points at the repeated key and names its first occurrence, because the block looks valid line by line. A key that is itself a list or mapping is not compared; see [the frontmatter parser](../parsers/frontmatter.md#metadata).

The commonest cause is a value that begins with a code span — the backtick is a reserved indicator in YAML, so the block never parses. Quoting the value or writing it as a block scalar fixes it, and both keep the backticks. See [the frontmatter parser](../parsers/frontmatter.md).

**It fires only where a frontmatter graph reads the file.** The frontmatter parser is what recognizes the block, so a repository with no `[graphs.frontmatter]` — or a file outside that graph's `files` globs — gets no finding, and the block's text is still withheld from the markdown graph. That is the same scoping every graph-derived rule has, and it is worth knowing because the markdown parser suppresses the block either way.

It is a rule rather than a hint because a repository whose derivations are declared in frontmatter needs a dropped block to be able to fail a run. It defaults to `warn` like every other rule, and promotes to `error` the same way.

**A baseline that does not exist is reported, not assumed.** `drft check` derives staleness by comparing the graph against the lockfile, so with no lockfile — or one with no entries — there is nothing to compare against and every staleness rule becomes a no-op. That used to be indistinguishable from a clean run: no findings, exit 0, either way. `no-baseline` states it once, at the run rather than per node.

It fires on three states, which are one fact — no usable baseline: the lockfile is absent, it carries no entries, or it could not be parsed. An unparseable lockfile also raises the `unparseable-lock` hint, which names the cause; the finding reports the consequence. `no-baseline` stays quiet when nothing in the graph could have been locked in the first place, since an absent baseline over a tree of directories alone covers everything there is to cover.

**An empty lockfile still runs the staleness rules. An absent or unparseable one does not.** Absent is the ordinary state of a repo that has never locked, and one finding per file would bury it. Unparseable means the baseline may be intact and merely unreadable, so reporting every node as unlocked would assert something drft cannot know. Empty means a baseline was established and then emptied — every lockable node really is unlocked, and `unlocked-node` says so per node, which is what keeps a promoted rule gating in the state where it matters most.

It is a rule and not a hint because a hint never decides an exit code. At its default `warn` a first `check` in a new repo reports a warning at exit 0, and a repo that wants a missing baseline to fail its run promotes it:

```toml
[rules]
no-baseline = "error"
```

A run with `--config` keeps no baseline, so it evaluates neither `no-baseline` nor the staleness rules. Promoting a staleness rule to `error` in such a configuration raises the `inert-history-rule` hint rather than gating. Promoting `no-baseline` to `error` makes every command exit 2, because that configuration asks for a baseline the run cannot have. See [naming a configuration at call time](../config.md#naming-a-configuration-at-call-time).

**`unlocked-node` covers the partial case**, where a lockfile exists but a given node has no entry in it. Which nodes can be locked is asked of the lockfile writer rather than derived independently, so the rule and the writer cannot disagree: a directory and an unreferenced escaping symlink carry no hash and no outbound edge, are absent from a correct lockfile by design, and are never reported. An unlocked node subsumes its outbound `new-edge` findings, the way a stale node subsumes its `stale-edge` findings — the node having no baseline is the single fact behind every one of them. The subsumption is applied after severity and ignore globs, so silencing `unlocked-node` restores the `new-edge` findings it was standing in for rather than dropping both.

**In a repo that locks only what it reads**, every file never named to `drft lock` reports this, which in a source tree means most of it. That is accurate rather than noisy — those files genuinely have no baseline — but it is not always what a repo wants to see on every run. Narrow it the way any rule is narrowed, with a severity of `off` or an `ignore` glob:

```toml
[rules.unlocked-node]
ignore = ["src/**", "tests/**"]
```

Narrowing it this way gives up what the rule reports — an ignored path with no lock entry no longer says so — while leaving the `new-edge` findings that predate it in place. That is a reasonable trade for a tree you do not track, and a bad one for a tree you do, so scope the glob to the former.

A node with no entry of its own can still be the target of a locked edge, whose recorded target hash catches an edit to it. `unlocked-node` reports the absent baseline, not an absence of checking.

**A link to a directory tracks the directory, not its contents.** Directories are nodes, so the edge resolves and `unresolved-edge` stays quiet — but directories carry no hash, so nothing inside one is tracked and no descendant's change makes the linking file stale. A doc citing `` `src/` `` reads as an inventory of that tree and is not one. Link the file that carries what the prose claims — `src/lib.rs` over `src/` — when you want the promise tracked.

**A hash that appears or disappears is a changed hash.** A link locked while its target was missing, ignored, or a directory records no target hash. When a readable file later enters the graph at that path, the linking file was never reviewed against it, so `stale-edge` reports it, with `(none)` standing for the absent hash. The reverse counts too: a locked file that becomes a directory, a symlink, or unreadable is `stale-node`, and a file locked against it is `stale-edge`. A directory or symlink appearing where a target was missing carries no hash either, so it resolves the link without making it stale. A target that stops resolving raises `unresolved-edge` instead of `stale-edge`.

`unresolved-edge` carries a `cause` when the link text would resolve from the graph root but not from the declaring file. Links resolve relative to the file that declares them, so a root-relative path fails against a target nobody wrote and reads as a typo; the `cause` names the base and suggests the rewrite. It is withheld for paths written `./` or `../`, which are relative by intent. A path starting with `/` is never read from the graph root, as a repository renderer reads it: the `cause` says so, and either suggests the declaring-file-relative spelling, when the root-relative reading names a node, or says that reading names nothing either. The check runs per link occurrence, so a target cited from several places carries the cause when any one of those links is bare. The finding names every line, while the cause names the available source lines carrying the selected bare spelling. It renders as an indented line under the finding in text output and as a `cause` field in JSON.

`unresolved-fragment` checks the other half of a link. A markdown parser publishes the `#fragment` addresses each file it reads answers to — the GitHub slug of every heading, in document order, with GitHub's `-1` disambiguator on a repeat — and a link carrying a fragment its target does not define is a broken reference that the file existing does not save. The finding names the citing line rather than the edge, so a source citing two anchors of one target implicates only the wrong one.

Matching is exact, and deliberately so: drft slugs the **heading** and compares the fragment to the result, never slugging the citing side. Normalizing the fragment would accept `#OBS 92` for an `obs-92` anchor, which a browser sends as `#OBS%2092` and does not find — and certifying a link that 404s for a reader is the one thing sub-file addressing must not do.

The one transformation drft does apply is percent-decoding, because a browser applies it too: `#caf%C3%A9` resolves to a `café` anchor, and a permalink copied from the address bar is encoded for any non-ASCII anchor. Decoding accepts exactly what the platform accepts and loosens nothing — `#OBS%2092` still decodes to `OBS 92` and still misses.

Id matching is case-sensitive, so a fragment differing from an anchor only in case is broken rather than untidy. It carries a `cause` naming the anchor it meant, which makes the fix obvious without excusing it.

A fragment is only checked against a target some parser read. A link into a `.rs` file, into a symlink, or into a markdown file outside the graph's `files` scope has **unknown** fragments rather than broken ones, and drft says nothing. Only a graph whose parser publishes anchors is authoritative about them, so a file writing `anchors:` in its own frontmatter claims nothing. A file that was read and defines no headings is the opposite case: every fragment into it is broken. An unresolvable target reports `unresolved-edge` alone — the fragment is the lesser half of the same mistake.

**Anchor-only links are not checked.** `[see](#section)` names no file, so it produces no edge and the rule never sees it — which is the most common broken fragment in a long document, and the gap worth knowing about. Write the path (`[see](./this-file.md#section)`) to have it checked.

A finding is about an item in the graph. A statement about the _run_ that produced it — an unknown rule name, a selector that matched nothing — is a [hint](../reading.md#hints) instead, carried on the result document rather than in `diagnostics`.

Staleness is computed locally — per node and per edge, with no recursive propagation — so dependency cycles can't loop or produce ambiguous staleness. A stale node subsumes its outbound `stale-edge` findings; a removed node subsumes its `removed-edge` findings. A stale node's subsumption, like an unlocked node's, is applied after severity and ignore globs, and only by a `stale-node` at least as severe as the `stale-edge`. So silencing `stale-node`, ignoring a path under it, or promoting only `stale-edge` to `error` keeps the edge findings.

## Per-rule configuration

```toml
[rules.detached-node]
severity = "off"

[rules.unresolved-edge]
ignore = ["CHANGELOG.md", "LICENSE"]
```

- `severity`: `"error"`, `"warn"`, or `"off"`
- `ignore`: globs matched against the finding's subject path

An `ignore` set directly under `[rules]` (rather than `[rules.<name>]`) applies to every rule, unioned with each rule's own `ignore`:

```toml
[rules]
ignore = ["vendor/**"] # don't validate these files under any rule
```

This suppresses findings _about_ the matched files (their staleness, broken internal links, detachment) but not findings about your files that depend on them — a `stale-edge` whose subject is your file survives, since its subject isn't matched. The files stay in the graph, so your links to them still resolve. This is distinct from the top-level `ignore`, which removes paths from the graph entirely.

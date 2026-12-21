---
purpose: configure the walk, graphs, and rules through .drft/config.toml or --config
sources:
  - ../src/config.rs
  - ../src/cli.rs
  - ../src/main.rs
  - ../src/layout.rs
  - ../src/lock.rs
  - ../src/sources/fs.rs
---

# Configuration

`.drft/config.toml` configures the walk, the graphs, and the rules. Its parent project directory is the graph root. drft reads it only in the start directory, the working directory or `-C`, and searches no directory above it. Every `.drft` directory and its descendants are reserved project state and stay outside filesystem graphs. To build a graph without a `.drft` directory, name the configuration at call time with `--config`.

## Naming a configuration at call time

`--config <path>` reads the configuration from a file, and `--config -` reads it from stdin, instead of discovering `.drft/config.toml`. Use it when you need a graph but no project state: a task queue kept in frontmatter, a notes folder that is not a repository, or a script that brings its own specification.

```sh
drft --config - -C notes nodes --all --format json <<'EOF'
[graphs.notes]
parser = "frontmatter"
files = ["**/*.md"]
edge_keys = ["after"]
EOF
```

A run with `--config` behaves as follows:

- It uses the start directory, the working directory or `-C`, as the graph root, and resolves a relative `--config` path against it.
- It reads no project state under `.drft/`. The repository ignore sources described under [ignore](#ignore) still apply.
- It keeps no baseline. The staleness rules and `no-baseline` are not evaluated, `impact` reports no `removed-edge` or `removed-node` findings, and `drft lock` and `drft init` refuse the option.
- It refuses a root that is not a directory or that lies inside a `.drft` directory.

The configuration goes through the same parser and validation as `.drft/config.toml`, with nothing merged from other sources. Two settings configure nothing without a baseline, and both raise a [hint](reading.md#hints): a staleness rule promoted to `error` raises `inert-history-rule`, and an `[experimental.usage]` section raises `inert-usage-section`. A configuration that promotes `no-baseline` to `error` asks for a baseline the run cannot have, so every command but `guide` exits 2 rather than pass without one. `--config -` exits 2 when stdin is a terminal or delivers nothing but whitespace, with or without a leading byte-order mark; an empty file is still a valid configuration.

drft reads exactly the file you name. A path inside a repository is content a checkout can change, so name a file you trust.

## Committing the config and lockfile

drft has no setup mode and no flag for this. Whether `.drft/config.toml` and `.drft/lock.toml` are tracked is your decision, expressed through `.gitignore` and whether CI runs `drft check`. Common shapes include:

**Tracked.** The graph and its reviewed baseline are shared, `drft check` in CI gates on drift, and staleness is a claim the repository makes to everyone who clones it. This is the right default for a team that has adopted drft together.

**Tracked config, untracked baseline.** The graph definition is shared, while each working tree keeps its own reviewed state. Ignore only `.drft/lock.toml`.

**Untracked.** A clone gets no graph, nothing gates, and staleness is a fact about one working tree. Use it to run drft on a repository whose owners have not adopted it, or when drft is an authoring aid you reach for while writing rather than a check the project enforces. This repository is the second case; its `.gitignore` names both files with a comment saying so.

Keep `.drft/lock.toml` a regular file. When it is a symlink, every command in the project exits 2 before reading project state, because a link a checkout delivered would make drft read whatever file it names. drft also reads the lockfile only as a regular file: `check`, `impact`, and a scoped `drft lock` exit 2 on a named pipe or device at that path, and `drft lock --all` replaces it with a regular file and raises `replaced-unreadable-lock`. `.drft` itself must be a real directory.

Tracking never changes graph membership. drft prunes `.drft` structurally, so neither configuration, baselines, temporary lock writes, nor future project state appear in `drft nodes` or a generated lock.

## Legacy root-level files

drft does not read root-level `drft.toml` or `drft.lock`. If either file exists at the selected graph root, repository-dependent commands exit 2 before parsing configuration, building the graph, recording usage, or writing output. The error names each manual move to `.drft/config.toml` or `.drft/lock.toml`.

Create `.drft` and move each legacy file without changing its contents. If a destination already exists, reconcile the two files manually; drft selects neither and never overwrites one. `drft init` applies the same checks to its requested directory and performs no migration.

## ignore

```toml
ignore = ["target/**", "drafts/**"]
```

The `fs` graph walks every file under the graph root, including dot-directories like `.github/`. It prunes version-control stores (`.git`, `.hg`, `.svn`, `.jj`) and every `.drft` state directory. `ignore` removes paths from that walk by glob. There is no `include`: the graph is everything under the root minus reserved state, configured globs, and active repository ignore sources.

In a Git repository, discovery applies the same three pattern sources as Git, in the same precedence order: repository `.gitignore` files, the per-clone `.git/info/exclude`, and the effective `core.excludesFile`. drft reads `.gitignore` files from the graph root through the repository root, plus nested files under the graph root. It asks Git to resolve machine-local configuration, so repository-local overrides and included configuration select the same global excludes file that Git uses.

Machine-local sources can make graph membership differ between clones. A path ignored through either source stays out of the local graph and out of a newly written lockfile, just as it stays out of Git's untracked working-tree surface. Use repository `.gitignore` or configured `ignore` globs when every clone needs the same exclusion.

In a native Jujutsu repository without a Git working tree, repository `.gitignore` files still apply and the two Git-only sources do not. Outside a Git or Jujutsu repository, drft does not consult repository ignore files, including those of a clone, worktree, submodule, or Jujutsu repository inside the tree. `.ignore` files never affect discovery.

Run `drft config --show-ignores` to list the repository `.gitignore` files drft consults and confirm which source classes are enabled. Add `--format json` for structured output. The command only reads configuration and ignore policy; it does not build the graph or update `.drft/lock.toml`.

Config globs have no negation. A pattern starting with `!` in the top-level `ignore`, a graph's `files`, `[rules] ignore`, or a rule's own `ignore` is a config error, because the glob library would read the `!` as a literal character and the pattern would match only paths that start with one. Write each list so it matches only what it names. To keep a directory out of a graph's `files`, list the directories to keep, or remove it from the walk with `ignore = ["archive/**"]`; `archive/` alone matches the directory but not the files beneath it.

This top-level `ignore` is a **discovery** filter: matching paths never become nodes, so nothing links to them and nothing is validated against them. To keep files in the graph (so your links to them resolve and stay drift-tracked) but skip _validating_ them, use the rule-level `ignore` instead — see [rules](rules/README.md).

## graphs

A graph pairs a file scope (`files`) with a parser that interprets the matched files. The `fs` graph is implicit and always built — it owns the identity space (paths) and contributes each file's `type` and `hash`. There are no default graphs: declare each one you want under `[graphs.<name>]`, and that set is the whole set.

```toml
[graphs.markdown]
parser = "markdown"
files = ["**/*.md"]

[graphs.frontmatter]
parser = "frontmatter"
files = ["**/*.md"]
```

| Field           | Required | Default       | Description                                                                 |
| --------------- | -------- | ------------- | --------------------------------------------------------------------------- |
| `parser`        | yes      | —             | How to interpret the files (see [parsers](parsers/README.md))               |
| `files`         | no       | `["**/*.md"]` | Globs scoping which files the parser reads; an empty list is a config error |
| `edge_keys`     | no       | none          | `frontmatter` only — the frontmatter keys whose values yield edges          |
| `required_keys` | no       | none          | `frontmatter` only — the top-level keys every file in scope must carry      |
| `allowed_keys`  | no       | none          | `frontmatter` only — closes the key set: the keys a file may also carry     |

`files = []` exits 2 with a config error naming the graph, because an empty list names no file. List the globs the graph reads, `["**"]` for every file, or omit `files` for the markdown default. drft does not check that a non-empty list matches any file.

`edge_keys` names what the graph tracks: every string value reachable through one of those keys is an edge, and every other field is node metadata. drft never decides whether a value looks like a path, so a value naming nothing that resolves raises `unresolved-edge` rather than disappearing.

Omitting it is a supported shape — a frontmatter graph may exist purely to seed node metadata — so the graph loads, emits no edges, and says nothing about it. `edge_keys = []` is that same state written out: an empty set names nowhere to look, so it behaves identically.

Declaring keys states an expectation the corpus can fail to meet, and that is the state worth reporting: a graph declaring `edge_keys` that ends up with no edges raises an `edge-keys-matched-nothing` hint. A misspelled key otherwise produces a graph tracking nothing while the config says otherwise, at exit 0.

It applies to the `frontmatter` parser only — `markdown` has no keyed structure — and declaring it elsewhere is a config error. See [the frontmatter parser](parsers/frontmatter.md#naming-the-keys-that-yield-edges).

`required_keys` names the top-level keys every file in the graph's scope must carry. Each file that lacks one raises `missing-key`, which names the keys it lacks and the graph that requires them:

- A file with no frontmatter block, or one drft could not read from disk, lacks every key.
- A key with any value is present, including null (`title:`, `~`), `""`, `[]`, and `{}`.
- A file whose block cannot be read as YAML, or whose bytes are not UTF-8, raises `unreadable-frontmatter` or `unreadable-text`. That finding stands in for `missing-key` when it is at least as severe, so promoting `missing-key` alone to `error` still fails on such a file.

Keys are matched literally against the keys the node's metadata records: `meta.owner` names a top-level key with a dot in it, not a nested one, and a key written as `~:` is recorded as `null`. Only presence is checked: whether a value may be empty, or must have a type, is a separate question `required_keys` does not answer. An empty or repeated entry is a config error. Like `edge_keys`, it applies to the `frontmatter` parser only.

`allowed_keys` closes the graph's key set. With it declared, a file in the graph's scope may carry only the keys listed in `required_keys` or `allowed_keys`, and each file declaring any other top-level key raises `unknown-key`, which names those keys, the graph, and the keys it allows:

- A key may appear in both lists, so `allowed_keys` can name the whole set.
- An allowed key may be absent, and holds any value when present. Keys nested inside it are not checked.
- `edge_keys` does not allow a key. A top-level key that yields edges must be in one of the two lists too, or a file carrying it raises `unknown-key` while its edges are still built. An edge key that appears only nested inside an allowed key needs no entry.
- `allowed_keys = []` allows only the required keys, or none at all when nothing is required.
- A file with no frontmatter block declares no keys, so it raises no `unknown-key`. Nor does a block that is not valid YAML, or a file whose bytes are not UTF-8; those raise `unreadable-frontmatter` or `unreadable-text` instead.

Without `allowed_keys` the set stays open, and a file may carry any key. Keys are matched literally, as `required_keys` matches them. A YAML merge key is not expanded: `<<: *defaults` declares a key named `<<`, which a closed set must allow like any other, as it must the key holding the anchor. An empty or repeated entry is a config error. Like `required_keys`, `allowed_keys` applies to the `frontmatter` parser only.

These are the only accepted keys. Any other key is a config error naming the key and the accepted set. A graph table that parses is read as a graph that works, so an option drft does not support fails loudly rather than being silently discarded.

The graph's name is its compose-time namespace: its facts nest under `@<name>` in the composed graph. A name must not contain `@`, start with `_`, or be `fs` — all reserved. `fs` is always built without being declared, and is a provider rather than a parser, so `parser = "fs"` is rejected too. With no `[graphs.*]`, only the `fs` graph is built.

## rules

Every built-in rule is on at `warn`. Configure severity and ignore globs under `[rules.<name>]`:

```toml
[rules]
ignore = ["vendor/**"] # global: suppress every rule for these subjects
stale-node = "error" # shorthand: severity only
stale-edge = "error"

[rules.detached-node] # table form: severity + ignore
severity = "off"

[rules.unresolved-edge]
ignore = ["CHANGELOG.md"] # globs matched against the finding's subject
```

The `ignore` key directly under `[rules]` is a **diagnostic** filter applied to _every_ rule, unioned with each rule's own `ignore`. Unlike the top-level `ignore`, matching paths stay in the graph — they still resolve links and carry drift hashes — so a file of yours that links a suppressed one is still flagged when that target changes (the finding's subject is your file, not the suppressed one). Use it for whole groups you depend on but don't own: "validate my files, not theirs." (`ignore` is a reserved key here; no rule may be named `ignore`.)

| Field      | Required | Default | Description                                     |
| ---------- | -------- | ------- | ----------------------------------------------- |
| `severity` | no       | `warn`  | `"error"`, `"warn"`, or `"off"`                 |
| `ignore`   | no       | none    | Globs — suppress findings whose subject matches |

Any other key in a `[rules.<name>]` table is a config error. An unknown rule _name_ only warns, since both fields default and a misspelled rule would otherwise configure nothing in silence. The warning is an `unknown-rule` [hint](reading.md#hints), carrying the config key as its locus.

See [rules](rules/README.md) for the full set.

## experimental.usage

```toml
[experimental.usage]
enabled = true
```

Opt in to bounded local command records on macOS and Linux. The default is `false`; missing or empty tables leave collection disabled. Unknown experimental keys and incorrect types are configuration errors, including when disabled. See [local usage records](usage.md) for coverage, cache paths, retention, and manual copying. A shared config opt-in applies to every user of that config; records stay in each user's local cache. Only a discovered `.drft/config.toml` opts in; a configuration named with `--config` never does.

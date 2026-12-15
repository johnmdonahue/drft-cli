# drft

A drift checker for linked files, built for LLMs and humans working in the same repo.

When one file derives from another — a doc from code, a summary from its source, a plan from the research behind it — a change to the source can leave the dependent out of date. drft records these derivations as links in a graph, snapshots a reviewed baseline with `drft lock`, and reports which files a change has left stale or otherwise drifted. Staleness is one kind of drift; the graph's shape drifts too — a broken link, a removed file, a new edge — and drft reports those as well.

Whether a flagged derivation still holds is a reading, not something a linter can settle, so drft surfaces it for review rather than asserting it's broken. `drft impact <file>` lists what to review before an edit. `drft nodes <path>` reads a file's declared metadata so an agent can orient without opening it. `drft check` reports drift; `drft lock` records that a change was reviewed.

Each `.drft/config.toml` defines one graph root, and drft reads it only in the directory it runs in: run drft from the project root, or pass `-C <root>`, with paths relative to that root. To read a graph without project state, pass the configuration at call time with `--config <path>`, or `--config -` for stdin; the start directory becomes the graph root and no baseline is kept.

## Install

```bash
cargo install drft-cli    # via Cargo
npm install -g drft-cli   # via npm
```

Or download a prebuilt binary from [GitHub Releases](https://github.com/johnmdonahue/drft-cli/releases).

The binary is called `drft`.

Run `drft guide` for the installed binary's edit workflow, `drft guide <command>` for one command's contract, or `drft guide --format json` for the complete contract as structured data. It works without a repository or configuration file.

## Quick start

```bash
drft init                 # create a .drft/config.toml
drft check                # validate the graph
drft lock --all           # snapshot every file's hash as the baseline
drft check                # now detects staleness too
```

## How it works

drft builds a **set of independent graphs** and merges them by path:

- **`fs`** — walks the tree under the root (minus `.drft`, version-control metadata, `ignore`, and active repository ignore sources), typing each file, symlink, and directory as a node and hashing the ones with content. This is the identity space.
- **`markdown`** — link edges from `[text](path)` body links, plus the `#fragment` anchors each file answers to.
- **`frontmatter`** — edges from frontmatter values, plus the parsed frontmatter block as node metadata. Paths resolve relative to the declaring file, as its markdown links do. `edge_keys = ["sources"]` names the keys whose values are derivations; every other field is metadata only.

Composition merges the set into one graph, and `drft check` reads it to emit drift findings:

- **Broken links** — edges to a target with no defining node (`unresolved-edge`), and links whose `#fragment` names no anchor the target defines (`unresolved-fragment`)
- **Staleness** — a node's content, or a dependency's, changed since the last lock (`stale-node`, `stale-edge`)
- **Structure** — edges added or removed since lock, or a node with no connections (`new-edge`, `removed-edge`, `removed-node`, `detached-node`)

All rules default to `warn`. Override to `error` for CI enforcement or `off` to suppress. Dependency cycles are permitted — staleness is computed locally, and `drft impact` is cycle-safe.

## Commands

| Command                      | What it does                                                                                                    |
| ---------------------------- | --------------------------------------------------------------------------------------------------------------- |
| `drft init`                  | Create a default `.drft/config.toml`                                                                            |
| `drft guide`                 | Describe the installed binary's workflow and command contracts                                                  |
| `drft config --show-ignores` | Inspect the filesystem ignore sources                                                                           |
| `drft graph`                 | Render the composed graph as text or JGF (`--raw` for the set)                                                  |
| `drft nodes`                 | Project node metadata by path, subtree, or glob                                                                 |
| `drft edges`                 | Project edges (matched on source) by path, subtree, or glob                                                     |
| `drft impact`                | Show what depends on given files, or with `--direction outbound` what they depend on, sorted by review priority |
| `drft check`                 | Compare the graph against the lockfile for drift                                                                |
| `drft lock`                  | Snapshot hashes to `.drft/lock.toml` for staleness tracking                                                     |

`drft lock src/lib.rs docs/guide.md` locks those nodes and their outbound edges, merging into the existing lockfile. A lock asserts the locked state was reviewed, so scope it to what you actually read: a bulk lock also clears staleness you never looked at, including someone else's unfinished work. Paths all resolve before anything is written, so a typo fails the command rather than leaving a partial lock behind. The command reports what it wrote — `locked 2 nodes` and the names — so a lock that covered nothing is distinguishable from one that covered the files you meant.

The whole-graph lock is `drft lock --all`. `drft lock` with no paths errors (exit 2), so a scoped invocation whose shell expansion came back empty fails instead of widening to every node.

All commands accept `--format json`; `init` emits no success document. Run `drft --help` for flags, `drft guide` for the workflow, or `drft guide <command>` for a command's output contract.

`drft impact` reports the files that name the seed **directly** — one hop. That is the question an edit asks: each hit is a promise someone wrote down, so it lands a specific thing to check. Results come in review-priority order. The nodes past that hop are counted rather than listed: JSON's `beyond_depth` is how many `--depth all` would add, and text says so in a line after the results when there are any. Widen with `--depth <n>` when a hit turns out to restate the change, or `--depth all` for the full reachable set — what a rename sweep wants.

Pass every file you changed. Each hit names every link between it and the files one hop nearer your changes, with its line (and in JSON the destination as its parser read it), including links between the files you passed in, so a changed file that cites another changed file is reported too. A deleted file that other files still link is accepted. `-` reads the paths from stdin, so another tool's list composes: `git diff --no-renames --name-only --relative -z <rev> | drft impact -`, where `--no-renames` keeps a renamed file's old name, which the files still linking it point at. drft cannot see links written in files no configured graph parses, such as source code in a graph of markdown. JSON's `unparsed` counts the files in the graph no graph's `files` globs match, and walking inbound or both ways an `unparsed-files` hint names any of them that could link a seed other than itself, the first five by name, so a short list is not read as complete.

## Configuration

`.drft/config.toml` under the project root:

```toml
ignore = ["target/**"] # remove from the walk (also respects Git ignore sources)

[graphs.markdown] # fs is implicit; declare the graphs you want
parser = "markdown"
files = ["**/*.md"]

[rules]
stale-node = "error" # escalate for CI
stale-edge = "error"

[rules.detached-node] # table form for ignore globs
severity = "off"
```

See the [configuration reference](docs/config.md) for all options.

## LLM integration

drft grounds an agent in a codebase's structure without making it open every file. The read verbs project what the graph already knows:

- `drft nodes <path>` returns a file's metadata — its frontmatter fields (say, `purpose` or `sources`) plus its `fs` type and hash — so an agent learns what a file is _for_ without reading it.
- `drft edges <path>` returns what a file links to; `drft impact <path>` returns what depends on it, or with `--direction outbound` what it depends on, sorted by review priority.
- `drft graph` renders the whole composed graph as compact text, so a model reads the structure in one call without parsing JSON.

Use `--format json` for structured results — `drft impact` carries an actionable `fix` on each entry, naming the review the change asks for — and a `hints` channel carrying advisories about the run itself — a selector that matched nothing, a projection large enough to crowd the context it was meant to ground. See [Reading the graph](docs/reading.md) for the selector grammar, the `--namespace` / `--field` filters, and the hint set.

This repo runs drft on itself, as a local authoring aid rather than a CI gate: an agent maps a change's blast radius with `drft impact` before editing, then reviews what `drft check` reports and locks only what it read. Nothing about that is harness-specific, and no hook configuration ships here — the commands above are the whole interface.

## Docs

The [full documentation](docs/README.md) covers the graph substrate, parsers, rules, and configuration.

## License

MIT

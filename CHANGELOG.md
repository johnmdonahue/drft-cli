# Changelog

All notable changes to drft are documented here.

## 0.30.0 (2026-12-21)

### Breaking changes

- **A graph declaring `files = []` is a config error** (#233). An empty `files` list compiled to no filter, so every regular file in the walk was in the graph's scope and `impact` reported `unparsed: 0`, while the docs gave `files` a markdown default and defined `unparsed` as files no graph's `files` globs match. Such a config now exits 2, from a project `.drft/config.toml`, `--config <path>` and `--config -` alike. The error names the config file (or `<stdin>`) and the graph's key, and says to list the globs the graph reads, `["**"]` for every file, or to omit `files` for the `**/*.md` default. To keep what an empty list used to read, write `files = ["**"]`. Omitting `files` is unchanged.

### Changed

- **Every path operand that fails to resolve is named in one error** (#234). `nodes`, `edges`, `impact` and `lock` stopped at the first path operand that matched nothing, so a caller fixed one miss per call to learn the next. They now resolve every operand before failing, and the one error names each that failed to resolve, in the order given and separated by semicolons: every exact path or bare directory that matches nothing, and any invalid glob. Each part reads as that operand's error did alone. Two spellings that normalize to the same path under the graph root are named once. Exit status stays 2, nothing is written to stdout, and `lock` still writes nothing. A glob after a miss is now resolved too, so its `zero-match-selector` hint joins the error envelope. `impact` checks every argument before `-` reads stdin, wherever the `-` sits, so a mistyped argument fails at once instead of after the list on stdin closes. Checks after resolution, such as `lock` refusing a directory, still stop at the first case.

## 0.29.0 (2026-12-18)

### Added

- **A frontmatter graph can close its key set** (#231, closes #114). With `allowed_keys` declared, a file in the graph's scope may carry only the keys listed there or in `required_keys`, and each file carrying any other top-level key raises the new `unknown-key` rule, which names those keys, the graph, and the keys it allows. Like every rule it defaults to `warn`. A key may appear in both lists. Without `allowed_keys` the set stays open, so existing configs check as before. Only top-level keys are checked, `edge_keys` does not allow a key, and a YAML merge key is recorded as a key named `<<`.

### Changed

- **`missing-key` writes a key name holding a backtick as a JSON string** (#231), as `unknown-key` does, so one such key never reads as two in a message.
- **`drft guide impact` and `docs/reading.md` say how to follow only some graphs or edge keys** (#230): pass a narrower configuration with `--config`, which limits the traversal and not just the output.

## 0.28.0 (2026-12-18)

### Breaking changes

- **A config glob starting with `!` is a config error** (#227). drft's globs have no negation, so a pattern such as `!archive/**` in a graph's `files` read the `!` as a literal character, matched only paths starting with one, and loaded without a word. A leading `!` in the top-level `ignore`, a graph's `files`, `[rules] ignore`, or a rule's own `ignore` now exits 2. The error names the config file (or `<stdin>`), the key, and the pattern. For a `files` pattern written as a plain path glob, it gives the top-level `ignore` entry that drops those paths from every graph: it extends an existing `ignore` instead of declaring a second one, and turns a directory such as `archive/` into `archive/**`. A `!` after the first character, as in `[!_]*.md`, is unaffected, and CLI selectors still read a leading `!` literally. `docs/config.md` states the rule.

### Changed

- **`unresolved-edge` says why a link starting with `/` never resolves** (#228). drft resolves a link or declared frontmatter value relative to the declaring file, so `/data/registry.md` became an absolute path that names no node, and the finding carried no cause, while a repository renderer reads the same link from the repository root. The finding now carries a cause saying a leading `/` is not read as the graph root. When the root-relative reading names a node, the cause suggests the declaring-file-relative spelling (`./` for the declaring file's own directory), to which the link's own `#fragment` still applies; otherwise it says nothing in the graph is at that path either. A protocol-relative `//` link gets the explanation alone. Resolution is unchanged. The cause appears in `check` and `impact`, in text and in JSON, so a result can reach an existing `--max-bytes` budget sooner, and the docs no longer call a leading `/` relative by intent.

## 0.27.0 (2026-12-18)

### Added

- **Each frontmatter edge occurrence records the key path that produced it** (#223). Frontmatter occurrences in `edges` and `graph`, and frontmatter links in `impact`'s JSON, carry `key_path`: the path from the block's root to the value, as a JSON array of mapping keys and sequence indices, the form jq's `getpath` takes. It addresses the value in the declaring node's full metadata for the same graph, and a prefix of it addresses the entry holding the value's siblings. Values at different key paths are now separate occurrences even where they share a target, a line, and a spelling, which had merged into one. `impact`'s text output and markdown occurrences are unchanged; `drft guide impact` and `docs/reading.md` name the field. The result documents carry no schema version, so nothing in them signals the new field. The larger output can trip an existing `--max-bytes` budget or the `large-projection` hint sooner. `docs/parsers/frontmatter.md` § Link types describes the path, why `--field` narrowing can shift its indices, and the one case where it can miss or merge: a key that is itself a list or mapping, whose JSON text matches another key in the same mapping.

## 0.26.0 (2026-12-16)

### Changed

- **A path that matches no node says what the filesystem settles about it** (#219). When an exact path given to `nodes`, `edges`, `impact`, or `lock` matches nothing and no close node is suggested, the error ends with `— no such path under the graph root`, `— it resolves outside the graph root`, or `— the path exists, but it is not in the graph`. When a glob matches nothing and nothing in the graph sits under its leading literal directory, the `zero-match-selector` hint says that directory does not exist, is outside the graph root, or exists with nothing under it in the graph; those hints carry no `next`. drft makes a claim only where the filesystem settles it, and otherwise the message is unchanged: for example, a path that stays in the root but is spelled with `..`, a path in a different letter case on a filesystem that ignores case, or a directory drft cannot list. drft does not say why a present path is left out of the graph. Exit codes and results are unchanged.
- **A JSON budget refusal says how many of its bytes are hints, and whether the result would fit without them** (#217). In the JSON output of `nodes`, `edges`, and `impact`, `--max-bytes` already counted the hints in the result document, so a hint could push a result that would otherwise fit over the budget, and the refusal did not say so. A refusal over a document carrying hints now reads `rendered output is N bytes, H of them in hints, exceeding --max-bytes M`, then either says that without the hints it would fit, so resolve what raised them, or that even without the hints it would not fit. Refusals without hints, text output, `graph`, exit codes, and stdout are unchanged. `docs/reading.md` and `docs/rules/README.md` now say a hint never decides an exit code by what it says, but can reach one by its size.

### Removed

- **The unused `notify` and `notify-debouncer-mini` dependencies** (#218), and the crate's `homepage` key, which repeated `repository`. `Cargo.lock` carries 26 fewer packages.

## 0.25.0 (2026-12-15)

### Breaking changes

- **Walking inbound, `drft impact` names files no graph parses in one run-level `unparsed-files` hint, in place of a per-seed `unparsed-seed`.** A file no configured graph's `files` globs match can link a seed without appearing in the result, so a clean inbound result could be missing a citer, and `unparsed-seed` fired only for a seed that was itself such a file or was not in the graph. Walking inbound or both ways, when at least one seed resolved and an unparsed file is left to name, `unparsed-files` names them, the first five by name and the rest by count, with a next step to search them for references to the seeds or the files listed and to read any listed one. A seed is named only when another seed resolved, since `impact` never lists a seed as its own neighbour, so `unparsed` can be 1 with no hint. `unparsed-seed` keeps only its outbound case, attached to each seed that is a regular file no graph parses; a deleted or ignored seed no longer raises it. Walking both ways, both hints can appear. The JSON document's size changes with the new field and hint, which can change whether a result crosses `--max-bytes`.
- **`drft guide` prints the workflow, and `drft guide <command>` prints one command's contract.** Text without a command prints the workflow, the exit codes, and each command's name, summary, and `drft guide <command>`, in place of every command's contract and the global controls and output channels. Those stay in `drft guide --format json`, which still prints the complete contract. `drft guide <command>` prints that command's contract with the schema version, binary version, and schema policy, the same properties in text and JSON, under `command`. The guide's schema version is unchanged.

### Added

- **`drft impact`'s JSON carries `unparsed`** in every direction: the count of regular files in the graph outside every configured graph's `files` scope. 0 means every one is in scope for at least one graph; it says nothing about whether a file in scope could be read.
- **`drft guide --format json`'s workflow steps carry `contract` and `directions`.** `contract` names the command that prints a step's contract, null for a step that runs none. `directions` lists, for the review step, what each `impact` direction lists, and is empty elsewhere. `drft guide --help` lists the commands the new operand accepts.

### Changed

- **`drft guide`'s review step says which `impact` direction answers which question**: inbound lists files that link a changed file, outbound lists what a changed file links, URLs and paths not in the graph included, and both lists links in either direction in one result. It says `fix` is in the JSON result.

## 0.24.0 (2026-12-14)

### Breaking changes

- **`drft impact`'s text rows follow each link's direction.** Every edge row puts the file holding the link first, with its lines when the parser recorded them, `source:lines → target`, in every direction, as `drft edges` orients its edges. Rows used to put the impacted node first, so a row whose impacted node was the linked path read `target ← source:lines`: every row walking outbound, including rows for links to paths not in the graph, and some rows walking both ways. Text no longer marks the impacted node by position; JSON's `node` does. A link between two files the caller passed ends `both passed in`, in place of `also passed in`, and `--direction both` prints it once in text; JSON still carries it in both entries.
- **`drft impact`'s `fix` says which file to check against which.** For a link to a path in the graph or a URI, `fix` names the file holding it and what it links, then says to check the first against the second, whichever way the walk ran: `guide/setup.md:3 links spec/auth.md — check that guide/setup.md still agrees with spec/auth.md`. Inbound it used to say the linked path "may change"; outbound it said to review the linked path "if a change there relies on what it says", and named the linking files without their lines, which it now includes. Where both ends were passed in and neither is a path missing from the graph, it says to check them against each other, or to check each pair when one entry carries several such links. The wording for a path not in the graph is unchanged. The new rows and wording can change an output's size, so a result can cross an existing `--max-bytes` budget or the `large-projection` hint's threshold where it did not before.

### Changed

- **`drft guide`'s review step names a command.** It tells the reader to run `drft impact - --direction both --format json` with the changed paths on stdin, so a path `impact` cannot seed is skipped with a hint, to act on each listed entry's `fix`, and to read every hint. It warns that links written in files no graph parses are not listed. The step used to name no command. `docs/guide.md` describes the same step.
- **`impact`'s help describes its outbound walk.** The summary in `drft --help` and the guide begins "List what depends on the given files, or with --direction outbound what they depend on", and `drft impact --help` and the guide's option help say what inbound, outbound, and both list. `README.md` and `docs/reading.md` describe the outbound walk too.
- **`drft guide` and `docs/reading.md` say which seed `impact` reports in each direction.** A seed one hop from another seed: walking inbound, a seed linking another seed; outbound, a seed another seed links; both ways, either. `docs/reading.md` also says which node names two seeds: inbound, a node linking both; outbound, a node both link. Behavior is unchanged.

## 0.23.0 (2026-12-13)

### Breaking changes

- **`drft impact` counts what lies past `--depth` instead of ranking metrics.** JSON entries no longer carry `impact_radius` or `betweenness`, which counted the whole graph whatever the direction and depth, nodes already listed included, so they could not say whether widening would add anything. The result order is unchanged. A new top-level `beyond_depth` is the number of entries `--depth all` would add, and text says `N more nodes beyond --depth d; widen with --depth all` after the results when it is above 0.
- **`drft impact`'s `fix` names a linked path that is not in the graph.** A file linking one reads `docs/old.md is not in the graph, so README.md:3 links a path drft cannot resolve — repair or remove each link to it, or restore the file, unless the path is excluded from the graph on purpose`, where it used to say the path "may change". An outbound entry that is not in the graph reads `docs/note.md:2 links docs/missing.md, which is not in the graph — repair or remove each link to it, unless the path is excluded from the graph on purpose`.

## 0.22.0 (2026-12-13)

### Breaking changes

- **`drft impact` reports every link to check, including links between the files you pass.** Each impacted entry now carries `edges`, every edge between it and a node one hop nearer the seeds, in place of `via` and `lines`, which named one neighbour. Each edge lists its links with their line and the destination as parsed, trimmed of surrounding whitespace, before path resolution, fragment included. A seed reached from another seed in the walked direction is reported at depth 1 with `seed: true`; walking inbound, that is a seed linking another seed. Seeds used to be left out, so a changed file citing another changed file was never reported as impacted. Text prints one line per edge with the impacted node first, `source:lines → target` or `target ← source:lines`, and the links' fragments in brackets. The text suffix is `(depth d)`, adding `also passed in` for a seed; `radius` no longer appears in text, and JSON keeps `impact_radius`.
- **A bare `-` operand to `drft impact` reads paths from stdin.** Name a file called `-` as `./-`.
- **`drft impact`'s JSON `seeds` lists each path once**, in the order first given, where a path given twice, or in two spellings, used to appear twice.
- **`drft guide` names `impact`'s operand kind `seed-path`**, in place of `exact-node-path`, since a seed may be a path that current edges still target. The guide's schema version is unchanged.

### Added

- **`drft impact` accepts a deleted file that other files still link.** The files linking it are its dependents. Walking inbound, their links to it are reported as `unresolved-edge` wherever that rule applies. A path that is neither a node nor linked still exits 2.
- **`drft impact -` reads paths from stdin**, newline- or NUL-separated, so another tool's list composes: `git diff --no-renames --name-only --relative -z <rev> | drft impact -`. Each listed path that is not a seed is skipped and named in a new `unmatched-stdin-path` hint; an empty list raises `no-stdin-paths`. `--config -` cannot be combined with it.
- **`drft impact` says when a seed is a file no configured graph parses.** Links written in such files cannot appear in the result, so a clean-looking list of a code file's dependents was not complete. A new `unparsed-seed` hint says which links may be missing when a seed matches no graph's `files` globs. Walking inbound, it names the other unparsed files in the graph, other seeds included, the first few by name and the rest by count, and raises nothing when there are none. Walking outbound, it says the seed's own links cannot appear, when the seed is in the graph. Walking both ways, it gives whichever applies.

## 0.21.2 (2026-12-13)

### Fixed

- **A link locked while its target was missing now goes stale once a readable file enters the graph there** (#185). The lock records no hash for a target that was missing, excluded from the graph, a directory, a symlink, or a file whose bytes could not be read, and `check` treated that as nothing to compare, so the linking file never reported a dependency that gained content after it was locked. `stale-edge` now reports it, rendering the absent hash as `(none)`. A locked node is compared the same way: a symlink locked for its outbound edge that becomes a readable file raises `stale-node`. The reverse is reported too: a locked file that becomes a directory, a symlink, or unreadable raises `stale-node`, and a file locked against it raises `stale-edge`. A target that stops resolving still raises `unresolved-edge` rather than `stale-edge`. A lockfile hash containing a multi-byte character no longer aborts `check` or `impact`.
- **Silencing `stale-node` no longer hides `stale-edge`.** A stale node subsumed its outbound `stale-edge` findings before severity and ignore globs were applied. Turning `stale-node` off, ignoring a path under `[rules.stale-node]`, or promoting only `stale-edge` to `error` therefore dropped an edited file's edge findings, and a run gating on `stale-edge` passed. The subsumption now happens after policy, as `unlocked-node`'s does, and only when the `stale-node` finding is at least as severe.

## 0.21.1 (2026-12-12)

### Changed

- **`required_keys` checks that a key is present, whatever its value** (#199). In 0.21.0 a key whose value was null, empty, or blank counted as missing, so a deliberate empty value such as `needs: ""` read the same as a forgotten key. Now a key with any value passes, null and `""` included, and `missing-key` fires only when the key is absent, as it is from a file with no frontmatter block or one drft could not read. The `(empty)` marking is gone from its message. Whether a value may be empty is a separate question that `required_keys` does not answer.

## 0.21.0 (2026-12-11)

### Added

- **A frontmatter graph can declare `required_keys`** (#195). Each file in the graph's scope that lacks one of these top-level keys raises the new `missing-key` rule, naming the keys and the graph; it defaults to `warn` and can be promoted to `error`. A file with no frontmatter block lacks every key, and a null, empty, or blank value counts as missing. When a file's block cannot be read, or its bytes are not UTF-8, `unreadable-frontmatter` or `unreadable-text` stands in for it unless `missing-key` is the more severe. `impact` does not carry `missing-key`. Declaring `required_keys` on a markdown graph, or naming an empty or repeated key, is a config error.
- **`--config <path>` and `--config -` name a configuration at call time** (#188). drft builds the graph from the start directory and the named configuration, read from a file or stdin, without discovering `.drft/config.toml`. Such a run reads no project state under `.drft/` and keeps no baseline: the staleness rules and `no-baseline` are not evaluated, `impact` reports no `removed-edge` or `removed-node` findings, and `drft lock` and `drft init` refuse the option. A configuration that promotes `no-baseline` to `error` exits 2. A promoted staleness rule raises the new `inert-history-rule` hint, and an `[experimental.usage]` section raises `inert-usage-section`, because only a discovered project configuration can opt into usage collection. The missing-configuration error now names `--config`, and the invalid-graph-name error names the configuration's full path, as the other parse errors already did.

### Breaking changes

- **drft reads `.drft/config.toml` only in the start directory** (#193). It used to search upward from the working directory, or `-C`, for the nearest project. That search could answer for the wrong root: a start directory the enclosing graph excludes still built that graph and exited 0, and the search crossed out of a repository into an unrelated project above it. The start directory is now the project and the graph root. A run anywhere else exits 2, naming the directory it looked in. Run drft from the project root, or pass `-C <project root>`; either way, path operands resolve against that root, so a path written relative to a subdirectory needs its prefix. A start directory inside a `.drft` directory is refused, as with `--config`.
- **drft refuses a `.drft/lock.toml` symlink, and reads the lockfile only as a regular file.** `check`, `impact`, and `lock` read the baseline through such a link, so a cloned repository could make them read whatever it named; a link to a device hung them or exhausted memory. Now every command in a project whose lockfile is a symlink exits 2 before reading project state, including `graph`, `nodes`, `edges`, and `config --show-ignores`, which never read the lockfile. A spelling a case-insensitive filesystem treats as the same name is covered. A named pipe or device placed at the path itself is no longer read: `check`, `impact`, and a scoped `drft lock` exit 2, and `drft lock --all` replaces it with a regular file, raising `replaced-unreadable-lock`. `drft lock` replaced a link with a regular file on its first write, so only a project that never locked through its link depended on one.

### Fixed

- **A frontmatter key named twice no longer keeps its last value in silence** (#187). A mapping that names one key twice, at any depth, now raises `unreadable-frontmatter` on the repeated key's line, naming the first occurrence. Like any other block drft cannot read, it contributes no metadata and no edges. Keys compare by the name the metadata gives them, so `1` and `"1"` also collide, and an alias key compares as the scalar it names. A key that is itself a list or mapping is not compared. Text output now also escapes control characters in finding messages, which can carry a key's text.
- **Outside a repository, a nested repository's `.gitignore` no longer hides files** (#186). drft reads no repository ignore file outside a Git or Jujutsu repository, and `drft config --show-ignores` says so. A clone, worktree, submodule, or Jujutsu repository inside the tree still had its own `.gitignore` applied, so its ignored files silently left the graph. They are now nodes, matching the report.
- **Concurrent scoped `drft lock` runs naming different files no longer lose each other's entries** (#130). Two such runs could both report success while the later write discarded the earlier one's entry. On macOS and Linux, a lock now holds the `.drft` directory from reading the baseline to replacing it. A run that finds it held says so on stderr in text output, waits up to 30 seconds, and exits 2 without writing if it is still held. Files are still snapshotted before the wait, so an edit made while waiting stays stale. Where the directory cannot be locked, the run proceeds and raises the new `unserialized-lock` hint. Other platforms, including Windows, do not serialize lock runs.
- **An older `drft lock` snapshot no longer replaces another run's claim** (#182). Each run snapshots files before it takes the writer lock. A run that read files earlier could therefore write after another run had locked, dropped, or created an entry, and replace that run's claim while both reported success. This happened on the same file, through a target the file links to, through a target that appeared after the snapshot, with a reviewed deletion written back, and with a whole-graph lock dropping a file another run locked after it appeared. When another run wrote an entry during this one, this run now writes its own entry only if that entry is still current, and otherwise exits 2 and writes nothing. On macOS and Linux the writer lock makes this exact; elsewhere, where runs are not serialized, it is best-effort. A path no other run wrote during the run is written as before: an unlocked edit is still recorded from the snapshot, and `check` reports it stale.

## 0.20.0 (2026-09-10)

### Breaking changes

- **Project configuration and baselines live under `.drft/`** (#177). Move root-level `drft.toml` to `.drft/config.toml` and `drft.lock` to `.drft/lock.toml` without changing their contents. drft reads only the new paths. If it finds either legacy file, it exits 2 before parsing configuration, building the graph, recording usage, or writing output. A destination that already exists is a conflict; drft selects neither file and never overwrites one. `drft init` creates `.drft/config.toml` and performs no migration.

  The project directory remains the graph root, including when commands run from a descendant. Every `.drft` directory and its descendants are pruned from filesystem graphs, so configuration, baselines, temporary lock writes, and future project state cannot become nodes or lock entries. Repositories still choose whether to track either file through ordinary Git policy.

## 0.19.1 (2026-09-10)

### Fixed

- **Discovery follows Git's effective ignore sources** (#111). Untracked paths excluded through `.git/info/exclude` or the effective `core.excludesFile` stay out of the graph, alongside paths excluded through repository `.gitignore` files. Repository, per-clone, and global patterns retain Git's precedence. `drft config --show-ignores` reports both machine-local source classes as enabled in Git repositories; `.ignore` remains disabled.
- **Wrong-base causes identify the matching occurrence lines** (#123). When an unresolved bare path would resolve from the graph root, its cause identifies the source lines carrying the selected spelling while preserving the aggregated finding and complete occurrence list.

## 0.19.0 (2026-09-07)

### Added

- Experimental opt-in local usage records for check, graph, nodes, edges, impact, and lock on macOS/Linux, with bounded retention and manual-copy documentation (#168).

## 0.18.0 (2026-09-04)

Adds an installed workflow guide, explicit read scopes and output budgets, and diagnostics explaining missing impact connections.

### Migration

- Add `--all` to whole-graph `drft nodes` and `drft edges` calls, including calls that specify only `--namespace` or `--field`. Otherwise, supply a selector.
- Supply actual file extensions and cwd-relative paths to `impact`, `nodes`, `edges`, and `lock`. A suggested correction is never selected automatically.
- Update impact JSON consumers for the always-present `diagnostics` array and text consumers for appended findings and revised empty-result messages. Inspect diagnostics separately from the exit code: completed impact reads exit 0 even when diagnostics have error severity.
- Accept clap's text stderr for missing or conflicting `lock` scopes, including when `--format json` is requested.

### Changes

- **Impact explains missing connections** (#147). Its text and JSON results carry construction findings from all configured graphs, unresolved findings on inspected edges, and adjacent historical losses from the optional lockfile. Historical edges do not extend traversal. The always-present `diagnostics` array uses the existing finding shape; `total` still counts impacted nodes. Configured severity and ignores apply, while a completed impact read still exits 0, including with error diagnostics. The guide describes these boundaries.

  Output budgets include diagnostics. Empty text results use the requested direction and qualify an answer with diagnostics as `in the current graph`. Zero-edge hints advise repairing unreadable files matched by that graph before checking other possible causes. File-read errors inform hint advice but remain without a construction finding of their own.

- **The installed binary describes its workflow** (#156). `drft guide` explains the edit, check, review, and scoped-lock loop in text or versioned JSON without reading a repository or config. Command syntax comes from clap; operational records share exit policies and result fields with dispatch.

  Lock's scope constraints are declared in clap alongside reader constraints. Missing or conflicting lock scopes still exit 2 without writing a baseline; their usage errors now use clap's text stderr format even with `--format json`.

- **Read commands accept an exact output budget** (#110, #42). `nodes`, `edges`, `graph`, and `impact` accept `--max-bytes <N>` and refuse before writing stdout when the complete UTF-8 result would exceed it. The count includes the final newline and JSON hints. Omitting the flag remains unbounded, and drft never truncates or summarizes a result.

  `nodes` and `edges` also require a selector or `--all`. A missing selector can no longer widen an empty shell expansion to the whole graph. `--all` may be combined with `--namespace` and `--field`, but not with a selector.

- **Path operands resolve exactly** (#155). `impact`, `nodes`, `edges`, and `lock` no longer append `.md` or fall through from a cwd-relative miss to a same-spelled node at the graph root. A unique likely correction is suggested without being selected. Directory and explicit glob selector behavior is unchanged.

- **Closed stdout readers end commands quietly** (#161). When a downstream reader closes stdout, drft exits 0 without a panic or pending text hints. This includes text projections and check output.

- **Text hints precede runtime errors** (#131, #162). Hints collected before a command fails are printed before its error. JSON keeps the hints in the single error envelope.

## 0.17.0 (2026-09-01)

Makes a lock's coverage observable. Every way of ending up with a baseline that does not cover what you think it covers was silent — a directory lock that wrote nothing, a lockfile that had gone missing, a node with no entry, a bare name that matched a different file — and each returned exit 0. The run now says what it locked, and `check` says when there is nothing to check against.

Also removes the last place drft guessed. A frontmatter value used to become an edge only if it looked like a path, so a derivation written any other way vanished without a finding. The declared key now decides, and nothing asks what a value looks like.

And it settles where a frontmatter block ends. Two parsers used to answer that question separately, so a file could be metadata to one and prose to the other — publishing an address it does not answer to, which then accepted every link written to it. One set of fence rules now decides, and a block nobody can read is reported instead of dropped.

Which leaves the last thing drft reconstructed. A block whose YAML is invalid used to be recovered by blanking its code spans and reading what survived, and what survived was not what the file said: a value written `` `widget-loader` is the entry point `` came out as `is the entry point`. Such a block is now reported, with the keys it declared, and the author decides how to fix it.

### Breaking changes

- **Each written link keeps its own occurrence metadata** (#108). Edges collapse every link from one source to one target, so the former scalar `link` and `raw` fields described only one spelling while `lines` listed all of them. A source citing two fragments of the same target therefore published one fragment as though every line used it. Edge metadata now carries `occurrences: [{ line, link?, raw? }]`, pairing each source line with that link's fragment-qualified target and literal spelling when those differ from the resolved target. `line` is always present; `link` appears only for a fragment-qualified target, and `raw` only when resolution changes the authored spelling. JSON and JGF consumers reading `.metadata["@<graph>"].lines`, `.link`, or `.raw` must read the corresponding optional field from `occurrences[]` instead.

  `--field` descends through lists of objects, so `--field line` reaches link occurrences and a field inside authored frontmatter lists remains projectable. Text output renders those lists as one `-`-marked block per entry, including empty entries as `- {}`, rather than collapsing them onto one JSON line.

- **`keys` is renamed `edge_keys`, and frontmatter edges no longer depend on what a value looks like** (#137, #134, #138, #112). The parser used to collect every string in the block and filter it through a shape heuristic — an explicit `./` prefix, a URI, or a plausible file extension, with anything containing a space rejected as prose. A value that failed produced no edge, no finding, and no record that the file had declared anything, so the commonest way to lose a derivation was to write one the heuristic did not recognize. Now the declared key is the whole of the signal: **every string value reachable through an `edge_keys` key is an edge**, and one naming nothing that resolves raises `unresolved-edge` exactly as a typo'd path does. The remedy is the reader's — fix the value, fix the config, or move the field to a key you did not declare. No alias for the old name, per no-backwards-compat.

  Two classes of value change behaviour, and both were defects the heuristic was hiding. A value naming a **directory** now resolves: drft has directory nodes, so a derivation naming one is legitimate, and it was discarded for having no dot. A value written as **markdown link syntax** — `[Label](target.md)` — is now diagnosed rather than silently dropped, rather than being unwrapped, because deciding what the author meant is the inference this removes. The finding names the target as resolved against the declaring file, so a value under `docs/guide.md` reads `docs/[Label](target.md)`; the literal text is on the edge's occurrence as `raw`.

  **If your `[graphs.frontmatter]` has no `keys` today, add `edge_keys` before upgrading, or the graph silently stops tracking anything.** Omitting the field used to mean "classify every value by its shape", which is what `drft init` scaffolded and what the docs recommended against but accepted. It now means "this graph has no edges", and the two are indistinguishable from the config alone. A repo that upgrades without migrating gets zero frontmatter edges at exit 0 — `drft impact` answers `no dependents found`, and with a tracked lockfile the loss shows as `removed-edge` findings until someone relocks. Name the keys your frontmatter actually uses:

  ```toml
  [graphs.frontmatter]
  parser = "frontmatter"
  files = ["**/*.md"]
  edge_keys = ["sources"]
  ```

  A config that _did_ declare `keys` fails loudly instead: the field is unknown, so drft exits 2 naming `edge_keys` as the accepted spelling. Only the shape-detection default degrades quietly, which is why it is called out here.

  Narrowing to named keys is itself a change in what the graph tracks: values under any other key stop being edges. That is the point of the field, but against a tracked lockfile each one leaves as a `removed-edge`, so review before relocking.

  **Expect findings on the first `check` after upgrading, concentrated rather than spread.** A corpus that writes every entry under `sources:` in markdown link syntax by convention gets one finding per such value, all at once, even where the inner target resolves. That is the diagnosis working, not a regression — but it arrives in a batch. Values that are genuinely prose (`TBD`, `needs review`, a date, a version) surface the same way. Against a tracked lockfile each new edge is also a `new-edge`, so the count roughly doubles; review them before relocking, since a locked prose value becomes a durable baseline entry.

- **A block only a code mask could parse is reported, not recovered** (#140, #112). The parser used to blank code spans and read the blanked copy whenever the block as written was not a YAML mapping. That recovered a block YAML rejects — a value opening with a backtick is the commonest, since the character is a reserved indicator there — by publishing values the file does not contain. ``purpose: `widget-loader` is the entry point`` was reported as `is the entry point`, with the span the author wrote silently removed, and a span inside a link value composed an edge target out of spaces. Such a block now yields no metadata and no edges, and raises `unreadable-frontmatter` naming the file and its opening line.

  The remedy is the author's, and it is one edit — quote the value, or write it as a block scalar. Both are captured verbatim, backticks included:

  ```yaml
  purpose: "`widget-loader` is the entry point"
  note: |
    `widget-loader` is the entry point
  ```

  This is also what closes the last silent drop (#140). A fenced code block inside a block scalar, closed by a longer fence than it opened with, never closed — the mask blanked every line below it, `sources:` included, and the residue was well-formed YAML, so nothing failed to parse and no diagnostic could fire. The file declared a derivation, drft dropped the key, and said nothing.

  **Expect findings on the first `check` after upgrading, on files that reported metadata before.** The rule's default severity is `warn`, so the exit code does not change unless you have promoted it. Against a tracked lockfile, a recovered block that stops contributing leaves `removed-edge` findings for whatever it used to declare.

- **A leading fenced block is frontmatter, and the markdown library decides where it ends** (#133). drft used to decide that itself: `mask_frontmatter` took its boundary from the frontmatter parser, so both halves of drft agreed with each other and disagreed with CommonMark about which fences open and close a block. That ran in two directions, and both were defects.

  Where **drft claimed a block the renderer does not** — a `----`, `---x` or `---\t` closer, a blank first line — drft read metadata out of text every renderer shows as prose, and masked the heading that text actually forms. `---\ntitle: Doc\n----` published `@frontmatter {"title": "Doc"}` and no anchor at all, so a link to `#title-doc` — an address GitHub really does answer to — came back as `unresolved-fragment`. Invented metadata and a false finding, together.

  Where **the renderer claims a block drft does not** — a setext title, a comment-only block, an opening fence with a trailing space or tab, a `...` closer — nothing masked it, so the markdown parser read the block's YAML as body content and slugged anchors out of it. That is the fabricated address of #133, and it silently accepted every link written to it.

  The rules are now the library's, read from it once and shared by both parsers rather than reimplemented beside it: a block opens on a line of exactly three dashes carrying nothing but whitespace, its first line is neither blank nor a closing fence, and it closes on a line of exactly `---` or `...` followed only by spaces. Both parsers read only a **leading** block, which is narrower than the library and is what keeps the rest of a document prose.

  **What changes for an existing repository, all of it visible on the first `check`:**

  A leading block that is **not a YAML mapping** — a comment-only block, a bare title between fences, malformed YAML — is now claimed by its fences and read by nobody, so it loses the anchors it used to publish and any markdown link written inside it stops being an edge. It raises the new `unreadable-frontmatter` finding naming the file, so this is reported rather than silent — wherever a frontmatter graph covers the file, since that parser is what recognizes the block. Against a tracked lockfile the lost links arrive as `removed-edge`.

  A block is frontmatter **only at the head of a file**. The markdown library will claim a fenced block wherever one appears; drft takes its answer only at byte 0. So a `---\nkey: value\n---` section partway down a document, or one below a blank first line, stays prose — a thematic break, a setext heading, another thematic break — and keeps the headings and links a reader sees. Nothing here changes for such a file.

  A block closed by anything that is not exactly `---` or `...` — `----`, `---x`, `--- x`, `---\t` — **stops contributing metadata**, because none of them is a closing fence. Those keys were being read out of what the renderer shows as prose, so the metadata was invented. Where that text forms a setext heading the heading now appears in `anchors`; where it does not, the file simply carries less. A repo gating on `[rules.unresolved-edge] severity = "error"` can go from **failing to passing**.

  A block whose **first line is blank**, or whose first line is `...`, stops being frontmatter, because the renderer will not open one either. Its headings and links are untouched — that is the thematic-break case working — but a repo that was getting metadata and declared edges out of such a block **loses both, and no finding covers it**.

  **Those two classes are the silent ones.** In both, the fences form no block drft recognizes, so there is nothing for `unreadable-frontmatter` to report — that rule fires on a block that _is_ recognized and cannot be read. Reporting these would mean guessing that a thematic break was meant as frontmatter. Against a tracked lockfile both surface as `removed-edge`, so the silence is bounded to a repo with no baseline.

- **`drft lock` prints a result document** (#120, #125). Text reports `locked 2 nodes`, `locked 1 node, dropped 1 entry`, or `locked 0 nodes`, followed by the node names; JSON emits `{locked, dropped}`. A scoped lock names the nodes it wrote, which is how a resolution the caller did not expect becomes visible; `--all` reports the count alone, since it resolves nothing and the listing would be a copy of `drft.lock`. Both name what they dropped: `--all` reports the entries its rebuild removes, so widening an `ignore` pattern and relocking no longer takes files out of the baseline in silence. Naming one path twice counts once. It previously printed nothing at all, which is what made a lock covering nothing indistinguishable from one covering the files you meant. **This breaks any consumer asserting `drft lock` is silent.** In JSON it also moves `lock`'s hints from the stderr `{"hints": […]}` envelope into the result document, where every other command already carries them; in text they still follow the result on stderr, as they do for every command. No alias, per no-backwards-compat.

- **An unlocked node subsumes its outbound `new-edge` findings** (#120). Adding a new file that links two locked files previously reported one `new-edge` per link; it now reports one `unlocked-node` naming the file. The subsumption is applied after severity and ignore globs, so silencing `unlocked-node` restores those `new-edge` findings rather than dropping both, and a finding is only subsumed by one at least as severe as itself — a `warn` `unlocked-node` never swallows an `error` `new-edge`, which would turn a failing run into a passing one. The node having no baseline is the single fact behind every one of those edges, and this is the subsumption `stale-node` and `removed-node` already apply to their own edge findings. The trade is real: `new-edge` carried line numbers and the subsuming finding does not.

- **A scoped lock over a lockfile carrying no usable baseline fails instead of proceeding** (#120). A `drft.lock` that cannot be parsed reads as absent, so `drft lock <path>` used to replace the entire baseline with just the paths named — every other entry gone, and the nodes behind them left as unlocked leaves whose loss no rule reported. A hint said the file was unreadable while the destruction happened anyway. A lockfile that _parses_ to zero entries is deliberately not refused: there is nothing in it to lose, so a scoped lock merges into it as it would in a repo never locked, and refusing would block a real sequence — a scoped lock clearing the last reviewed deletion empties the file, and the next one must still work. `no-baseline` reports that state at `check`, where it can be promoted to an error. `drft lock --all` is unaffected either way, since it rebuilds the baseline by design.

### New

- **Markdown anchors and `unresolved-fragment` findings** (#109). Markdown graphs publish the addresses their files answer to under `anchors`: GitHub-style slugs for rendered headings, with repeat disambiguation, plus raw `<a id>` and `<a name>` values. `drft nodes <path> --field anchors` projects them. `unresolved-fragment` reports a cross-document link whose target exists but does not define the cited fragment, naming only the occurrence that is wrong. Matching is case-sensitive, percent-encoded fragments are decoded, and a case-only mismatch carries a cause naming the available anchor. Targets outside a parser that publishes anchors remain unknown and quiet; anchor-only links still produce no edge and are not checked.

- **`unreadable-text` reports files that matched a text graph but are not valid UTF-8** (#135). The implicit `@fs` graph still records the file and hashes its raw bytes, while each configured markdown or frontmatter graph omits it because those parsers require text. That omission used to make a file with declared edges look like an empty filesystem node; `detached-node` was the only possible signal and could not say what was lost. The new finding names the file and every text graph that matched it. It does not guess whether arbitrary invalid bytes are Latin-1, Windows-1252, or another encoding. Files outside all text-graph globs stay quiet, so binary assets are unaffected. The rule defaults to `warn`; `[rules] unreadable-text = "error"` makes the loss fail a run.

- **`no-baseline` reports a lockfile that is absent, empty, or unreadable** (#120). Staleness is derived by comparing the graph against the lockfile, so with no lockfile — or one with no entries — there is nothing to compare against and every staleness rule becomes a no-op. That was indistinguishable from a clean run: no findings, exit 0, either way. It is a rule rather than a hint because hints never change an exit code, and a hint-only answer would leave an automated caller exactly as blind as it was. At its default `warn` a first `check` in a new repo stays quiet; `[rules] no-baseline = "error"` makes a missing baseline fail the run. An **empty** lockfile still runs the staleness rules where an absent one does not: absent is the ordinary state of a repo that has never locked, while empty means a baseline was established and then emptied, so every lockable node really is unlocked and `unlocked-node` reports each one. Skipping them there would have disarmed every staleness gate, `new-edge` included, in the one state where they matter most.

- **`unreadable-frontmatter` reports a block that was recognized and could not be read.** A leading fenced block is frontmatter by its fences alone, so its text is never rendered as content; when the YAML inside is not a mapping, the file contributes no metadata and no declared edges and used to look identical to a file that declares nothing. It is a rule rather than a hint because hints never change an exit code, and a repository whose derivations are declared in frontmatter needs a dropped block to be able to fail a run. Defaults to `warn`; `[rules] unreadable-frontmatter = "error"` makes it fail.

- **`unlocked-node` reports a node with no lock entry** (#120). A node absent from the lockfile was compared against nothing and reported nothing, so it was silently exempt from every staleness rule. Which nodes can be locked is asked of the lockfile writer rather than derived independently, so the rule and the writer cannot disagree — a directory and an unreferenced escaping symlink carry no hash and no outbound edge, are absent from a correct lockfile by design, and are never reported.

- **`nothing-to-lock` and `replaced-unreadable-lock` hints** (#125, #120). The first covers a locked path that carries no content to snapshot but is not a directory — an escaping symlink — which otherwise reported `locked 0 nodes` with no reason. The second fires when `drft lock --all` replaces a lockfile it could not read: the rebuild is correct, but it cannot know what the unreadable bytes held, so it says the drop list is incomplete rather than let an empty one read as "nothing was dropped".

- **A link naming the graph root resolves to `.`** rather than to the empty string. `..` from `docs/a.md` and `.` from a root file both name the graph root, which normalized away entirely: the edge target became `""`, a node reference the graph does not contain, and it was written to `drft.lock` and to the JGF export as a dangling one. The root carries no node — it is the graph rather than a member of it — so the edge is unresolved either way, but it is now a target you can read, and `..` (one level above the root) stays distinct from it. **A repo with such a link sees one `removed-edge` and one `new-edge` on the first check after upgrading**, and relocking settles it. This is a markdown-link fix as much as a frontmatter one.

- **Text output escapes control characters, so one record is always one line.** A path, a target, a node id, a frontmatter key, a graph name, or a hint locus can carry anything a filename or a YAML scalar can — including a newline, which put a second line into `drft check`, `nodes`, `edges`, `impact` and `lock` output carrying no severity or record prefix. Any log parser, grep, or hook reading text output read that as a different kind of record, and an unescaped key rendered one node as two blocks. Every text render site now escapes; **JSON, the JGF export and `drft.lock` are unchanged and carry the bytes the file carried**, which is what makes them the authoritative form. This is reachable on ordinary repositories only through an exotic filename, but a frontmatter value can hold a multi-line block scalar, and under this release every such value is an edge.

- **`edge-keys-matched-nothing` hint** (#137). A frontmatter graph declaring `edge_keys` that ends up with no edges. A misspelled key, a corpus that never uses it, or a `files` glob reaching nothing all produce a graph tracking nothing while the config says otherwise, at exit 0 with no output — the config-level twin of the silent value drop this release removes. The message names which of the two it is, because the remedy differs: a graph reaching no file at all says so and points at the globs, rather than blaming keys it never got to test. Declaring _no_ keys is deliberately not this state and says nothing: a frontmatter graph may exist purely to seed node metadata, and a graph that is as intended has nothing to report. `drft init`'s template declares `edge_keys` rather than scaffolding a graph that tracks nothing.

- **`resolved-elsewhere` hint** (#127). A scoped lock whose argument names no node from the directory it was typed in, but which matches a fallback candidate, reports which node it locked.

### Fixed

- **Repository `.gitignore` files above the graph root apply to discovery** (#111). A `drft.toml` in a repository subdirectory used to ignore only rules declared at or below that subdirectory, so a repository-root pattern could hide a file from Git while drft still indexed it. drft reads repository `.gitignore` files through the Git root while keeping `.ignore`, `.git/info/exclude`, and global excludes disabled. `drft config --show-ignores` reports the files and source classes used without building the graph or changing `drft.lock`.

- **`drft lock <directory>` fails instead of reporting a successful no-op** (#149). A directory is a graph node, but it carries no hash or outbound edges and therefore has no lock entry. Naming one used to print `locked 0 nodes`, emit a hint, and exit 0 without changing the baseline — indistinguishable to an automated caller from successfully locking the requested scope. Directory paths remain exact paths and do not expand into subtrees; name the reviewed files individually, or use `--all` when the whole graph was reviewed. A path that was formerly a lockable file and became a directory still succeeds by dropping its old entry.

- **A literal NUL no longer truncates frontmatter in silence** (#148). The YAML scanner treats NUL as end of input and returned the valid mapping prefix before it, so keys below the byte disappeared without a parse error. A recognized block containing NUL is now rejected wholesale as `unreadable-frontmatter`: it contributes neither prefix metadata nor prefix edges. NUL in body text remains body content.

- **A leading byte-order mark no longer costs a file its frontmatter** (#118). A frontmatter block opens with `---` at offset 0, so a BOM ahead of it meant no parser recognized the block. The file lost its metadata **and its declared edges**, and nothing said so: both parsers agreed there was no block, so no inconsistency surfaced and no finding fired — `detached-node` at exit 0, indistinguishable from a file that declared nothing. Some editors write a BOM by default, so this is silent data loss on ordinary files. Leading marks are now dropped in the text decode, which covers every text parser at once — marks plural, because a tool re-marking an already-marked file writes two, and stripping one would leave that file failing exactly as it did before. One consequence worth knowing: a U+FEFF that is genuinely content rather than a mark is indistinguishable at offset 0, so a file opening with one loses it from the text while keeping it in the hash. It is **not** dropped from the bytes drft hashes: a file's `b3:` is still the blake3 of the file as it sits on disk, so no hash moves and no `stale-node` appears on files nobody edited. Recognizing the block also stops the markdown parser reading it as body text, where a single-paragraph block followed by its closing `---` was a setext heading and published an address the file does not answer to. **Upgrading changes what `check` reports on mark-carrying files**, all of it the graph gaining what it should have had: `new-edge` where a file declares a source, `unresolved-edge` where the source it declares does not exist, `detached-node` disappearing as those files gain connections, and fragment findings moving as real anchors appear and fabricated ones vanish. None of it is drift. At default severities every rule involved is a warning and the exit code does not move. A repo that has raised one to `error` should know which: `new-edge` clears with the next `drft lock`, while `unresolved-edge` and `unresolved-fragment` are reporting a real problem the mark had been hiding, and stay until the file is fixed.

- **Frontmatter line numbers survive a multi-line code span** (#119). The edge scan reads the frontmatter block through a mask that blanks code spans, so that a span hiding a `:` cannot break the mapping. (The mask also gated a shape test at the time; that test is deleted later in this release, and the mask's remaining job is structural.) Blanking a span takes its newlines with it, which is deliberate — fusing a span's lines is part of what lets a block parse, since a span can hide a `:` that would otherwise break the mapping. It also made the masked copy shorter than the source, so every value below a span resolved one line too high per newline swallowed: a four-line span shifted by three. That wrong line is recorded on the edge and reaches `drft edges`, `drft impact`, and the location of every finding, which is where a reader navigates from. A real finding at a fabricated line costs more than its size suggests, because nothing indicates which part is wrong. The mask now records, for each masked line, which source lines its columns came from, and the edge scan corrects the reported line against that table. Per column rather than per line, because a value can sit after a multi-line span closes and share a masked line with the span's opening — mapping the whole line to where it began would report the opening line for a value the mask never touched. The masked text is unchanged, so the value a scalar carries — and therefore the edge target, the node it resolves to, and the lockfile entry — is byte-for-byte what it was; the reported line is the only thing that moves. (One derivative: `drft graph`'s large-projection hint states a byte size, which shifts when line numbers gain a digit.) A block that reaches frontmatter only through the fused mask now reports its real lines too, which it never did — and so does one containing a lone carriage return, which YAML counts as a line break where Rust's `str::lines` does not.

- **A code span in frontmatter no longer costs a block its edges** (#132). The edge scan read a copy of the block with code spans blanked, while the metadata read the raw block first. `strip_code` knows nothing about YAML, so a fence opened inside a block scalar latched its fenced pass and blanked every line below it — the declaring key included — and a backtick written as a literal character in two separate values blanked everything between them. The raw block stayed well-formed throughout, so drft contradicted itself: `drft nodes` printed the derivation, `drft edges` had none, and `detached-node` at exit 0 was the only thing said about the file. Nothing failed to parse, so no diagnostic keyed on a parse error can reach that class. The edge scan now chooses its rendering by the same test the metadata uses — the raw block where it is a YAML mapping, the masked copy otherwise — so the two cannot disagree about what a block says. Code spans were blanked before the link test at the time, per value rather than across the block, which kept a span from reaching past its own value. **Both the test and that per-value mask are deleted later in this release** — the declared key decides now — so a value carrying a span is an edge naming the value as written. **Upgrading moves findings on files carrying a code span in frontmatter, in three directions.** Edges appear where a block was losing them — the defect above. Edge targets change where a value contains a span: the target is the value as declared rather than the value with its spans blanked out, so `sources: ./notes.md` followed by a span names a target ending in that span and raises `unresolved-edge` instead of quietly resolving to `notes.md`. And more values became candidates than had been: one whose span blanks to surrounding whitespace, and — with no code span involved at all — one carrying leading or trailing whitespace, a tab, or the trailing newline a `|` block scalar keeps. Those were dropped in silence and mostly resolve, so a repo with no backticks anywhere in its frontmatter still gains edges here. (Candidacy itself is deleted later in this release; every string under a declared key is an edge.) At default severities the exit code does not move; a repo running `[rules] unresolved-edge = "error"` will see those runs fail, which is the config and the content disagreeing rather than drift.

- **A scoped lock no longer snapshots a file the caller did not name** (#127). A bare argument had `.md` appended and that invented candidate was tried _ahead_ of the path as spelled, so with both `docs/` and `docs.md` present, `drft lock docs` snapshotted `docs.md` — clearing its `stale-node` finding and writing a durable "this was reviewed" claim against a file nobody opened. The exact path now resolves first, in the lock resolver rather than the shared candidate helper — a reader only produces a projection, so the old order was harmless for `drft impact` and `drft nodes` and is unchanged there. The related case, where a bare name typed in a subdirectory falls through to a same-named node at the graph root, raises a new `resolved-elsewhere` hint naming the node actually locked. Reporting the locked key alone could not surface it, because that key is byte-identical to what the caller typed.

- **A directory lock no longer manufactures an empty baseline** (#125). In a repo that had never been locked, `drft lock <dir>` wrote a valid, parseable, zero-entry lockfile — a baseline covering nothing, produced by a command that reported success, which made every staleness rule a no-op while the file's presence made the baseline look established. A lock that writes nothing now leaves no lockfile behind. `drft lock --all` still rewrites an existing lockfile whatever it finds, including down to no entries — it is the rebuild, so afterwards the file reflects the tree, and skipping that write would leave entries for deleted files standing as `removed-node` findings the rebuild could not clear.

## 0.16.0 (2026-08-20)

Gives every command a run-level layer. A `hints` channel says what happened to _this invocation_ — a selector that matched nothing, a projection large enough to crowd the context it was meant to ground — where findings only ever describe the graph. And `drft lock` stops reading zero paths as every path, so a command substitution that matched nothing can't write a whole-graph review claim.

### Breaking changes

- **The whole-graph lock is `drft lock --all`** (#104). `drft lock` with no paths is a usage error (exit 2) naming both remedies, where it previously snapshotted every node. Zero paths is what a shell hands over when a command substitution matches nothing, so `drft lock $(cmd)` on an empty `cmd` turned a scoped invocation into a whole-graph one — silently, at exit 0, writing a claim that every node had been reviewed into a file that outlives the session. **This breaks any script, hook, or habit that relied on the bare form**: pass `--all` to snapshot the whole graph, which is the right call when regenerating a baseline and the wrong one otherwise. `--all` combined with paths is also an error, since the two state different scopes. There is no short form — spelling out the call that asserts whole-graph review is the point, and a long flag is greppable, so a hook or CI check can forbid `--all` while leaving scoped locks alone. `drft nodes` and `drft edges` keep their zero-selector default: for a reader the cost is a large read, not a durable claim.

- **`Finding.hint` is now `Finding.cause`**. `drft check --format json` emits `cause` where it emitted `hint`, and text output renders `cause:` where it rendered `hint:`. **This breaks any consumer reading `.diagnostics[].hint`.** The field names the likely reason a finding reads as the wrong problem — an `unresolved-edge` whose path would resolve from the graph root — which is what `cause` already called it in the rules reference and in its own test. The word is freed for the run-level `hints` channel added below, where a `hint` on a finding and a `hints` list on the document would otherwise mean two different things one letter apart. No alias, per no-backwards-compat.

### New

- **A `hints` advisory channel on every command**. A hint is a statement about the _run_ rather than about any item in the result: a selector that matched nothing, a projection large enough to crowd the context it was meant to ground, a misspelled rule name that configures nothing. Findings describe the graph; hints describe the run that read it. Each is `{name, locus?, message, next?}` — structured, so a reader can act on one by `name` or ignore it, which prose on stderr cannot offer. `locus` is not necessarily a path: a selector, a config key like `rules.stale-nodes`, or absent. The launch set is four: `unknown-rule` and `unparseable-lock` (both previously stderr prose, unchanged in stream and now structured in shape), plus `zero-match-selector` and `large-projection`. The last fires past 64KB of rendered output, measured after rendering rather than estimated, and reports the node count alongside the size since a byte count alone is opaque. In JSON the channel is a key on the result document; where a command prints no document (`init`, `lock`) or prints one that is a format rather than drft's own envelope (`drft graph --format json`, whose JGF root is exactly `graph`), the hints take a `{"hints": […]}` envelope on stderr instead, and join the error envelope on the error path. In text they go to stderr after the result, so a pipe carries only the projection. **Hints never change an exit code and never replace a guard** — `drft lock` with no arguments still refuses, and an unresolved path still errors, because an advisory an agent can skip does not stop it.

## 0.15.0 (2026-08-19)

Finishes the read verbs of the #90 query surface. `drft edges` projects the graph's edges, and `drft graph` gains a text rendering of the whole composed graph — so an agent can read nodes, edges, or the entire graph without parsing JSON.

### Breaking changes

- **`drft graph` defaults to text output** (#90). `drft graph` now honors the global `--format`, whose default is `text`, and renders the composed graph as `# nodes` / `# edges` sections. It previously always emitted the composed JGF as pretty JSON. **This breaks pipelines**: `drft graph | jq …` now feeds text to `jq`, which errors — pass `--format json` to restore the JGF document. `--raw` is unaffected — it stays JSON-only and ignores `--format`, so `drft graph --raw` is unchanged.

### New

- **`drft edges` projects the graph's edges** (#90). `drft edges <selector…> [--namespace <g>…] [--field <k>…] [--format text|json]` reads the composed graph's edge half, matched on source: the selector resolves to source nodes — the same vocabulary as `drft nodes` (exact path, bare directory standing for its recursive subtree, or a globset over node keys) — and the projection is every edge leaving them, the outbound one-hop view. With no selector, every edge. It stays distinct from `drft impact` (a transitive traversal from a seed set) and `drft check` (a whole-graph gate). `--namespace` and `--field` narrow the edge set and its metadata as they do for `nodes`; a mistyped source errors while an empty glob is exit 0. Text is one block per edge — `source → target` then its metadata; JSON carries `{ total, edges: [{ source, target, metadata }] }`. An edge with no per-graph metadata still projects. The metadata narrowing and text rendering shared with `nodes` moved into a new `projection` module.
- **`drft graph` renders the composed graph as text** (#90). Under the default `--format text`, `drft graph` prints every node's metadata under a `# nodes` header, then every edge under `# edges`, reusing the `nodes` and `edges` renderings — so a model reads the whole graph in one call without parsing JSON. `--format json` still yields the composed JGF (see the breaking-changes note on the default). Scoped selectors on `graph` are out of scope — `drft nodes` and `drft edges` cover scoped projection.

### Fixed

- **`@frontmatter` metadata keeps code spans** (#95). The frontmatter parser masks backtick code spans before scanning for link targets, so a `path.md` written in prose can't be mistaken for an edge. That masked buffer was also captured as node metadata, so an `@frontmatter` value like `purpose` came back with its code spans blanked — surfaced once `drft nodes` and `drft graph --format json` read frontmatter metadata as prose. Metadata is now captured from the raw frontmatter while edge extraction still runs on the masked copy, so code spans survive as authored and edges are byte-identical to before. A value that is invalid YAML on its own — one beginning with a backtick, or hiding a `:` in an unquoted span — still falls back to the masked parse; quoting it or using a `|` block scalar captures it verbatim.

## 0.14.0 (2026-08-18)

Adds the first read verb of the #90 query surface. `drft nodes` reads what the graph knows about a set of paths, so an agent can ground itself on a file's metadata without exporting and parsing the whole composed graph.

### New

- **`drft nodes` projects node metadata** (#90). `drft nodes <selector…> [--namespace <g>…] [--field <k>…] [--format text|json]` reads the composed graph's node half, scoped by a selector and narrowed by namespace and field. A selector is an exact path (cwd-aware, with the `.md` fallback `impact` and `lock` use), a bare directory standing for its recursive subtree (`docs/` ⇒ `docs/**`), or a globset pattern over node keys — the same vocabulary as `drft.toml`'s `files`/`ignore` — and `docs`, `docs/`, and `docs/**` all name one set. `--namespace` accepts the bare graph name or its `@`-prefixed key, filters the node set as well as the metadata, and errors on an unknown namespace with the declared graphs listed; `--field` narrows to named keys and lists only the nodes that declare them, so a wholly unmatched field is a legitimate empty result rather than an error. Text output is a first-class projection — one compact block per node — for reading without parsing JSON; JSON carries `{ total, nodes: [{ id, metadata }] }`. As a reader it expands selectors freely, so a mistyped path errors while an empty glob is exit 0. First increment of #90; `edges` and `graph --format text` follow.

### Fixed

- **`drft lock` clears a removed node when you name its deleted path** (#89). A file deleted from the graph left a `removed-node` finding that nothing could clear, because the path no longer resolved to a node to re-snapshot. Naming the vanished path now drops its lockfile entry, so a reviewed deletion clears the finding — the case the live graph alone could not resolve. Relatedly, the `.md` fallback is only tried when the named path has no extension, so locking `guide.md` no longer also invents a `guide.md.md` candidate.

## 0.13.0 (2026-07-30)

Makes the honest form of `drft lock` the convenient one, so agent guidance can scope the lock rather than ban it.

### New

- **`drft lock` accepts several paths.** `drft lock a.md b.md` locks exactly those nodes and their outbound edges, merging into the existing lockfile; with no arguments it still snapshots the whole graph. A lock asserts the locked state was reviewed, and the scoped form is what keeps that assertion narrow enough to be true — a bulk lock also clears staleness nobody looked at, including work another person has in flight. Accepting one path at a time pushed callers toward the bulk form for any multi-file change, which is the case where scoping matters most. Every path resolves before anything is written, so an unresolvable path fails the command (exit 2) rather than leaving a partial lock behind.

## 0.12.0 (2026-07-30)

Makes `drft impact` answer the question an edit actually asks. The output is a review list now, not a reachability dump.

### Breaking changes

- **`drft impact` reports one hop by default** (#75). It previously traversed unbounded, which on a repository where docs cross-reference normally returns most of the graph for a single seed. That is not a review list, and an oversized one trains its consumer to skip the output entirely, taking the real finding with it. The default is now `--depth 1`: the files that name the seed directly, each a promise someone wrote down. Every result still carries `radius`, so a wider set is reported without being enumerated. **This is a quiet change** — scripts calling `drft impact` keep working and silently return less. Pass `--depth all` to restore the previous behavior.
- **`--depth all` spells the full reachable set.** `--depth <n>` still bounds traversal to n hops. `--depth 0` is now a usage error pointing at `all`, rather than being given the maximal meaning — "0" reads as "traverse nothing", and a flag that silently means the opposite of what it says is worse than one that errors.

## 0.11.0 (2026-07-30)

Closes the ways drft could report success while tracking nothing: a config that parsed but did nothing, a frontmatter graph that turned any path-shaped value into an edge, and a broken link that named a path nobody wrote.

### Breaking changes

- **Unknown keys in `drft.toml` are now config errors** (#71). Extra keys in a `[graphs.*]` table, at the top level, or in a `[rules.*]` table were previously parsed and discarded, so a speculative option like `include_keys = ["sources"]` exited 0 having done nothing. All three now fail with exit 2, naming the key and the accepted set. A config carrying a typo'd or aspirational key was already not doing what it said; it now says so. Unknown rule _names_ still only warn — that path is unchanged.

### New

- **`keys` scopes the frontmatter graph to named keys** (#73). The parser classified by value shape, so any path-shaped frontmatter value became an edge whatever key it sat under — an API route (`route: /customers`) or a glob naming the files a rule governs both read as derivations. `keys = ["sources"]` on a `[graphs.*]` table using the `frontmatter` parser restricts edges to values reachable through those keys; a matched key contributes its whole subtree, and the key matches at any depth. Omitting `keys` keeps shape detection, so existing configs are unaffected. This replaces the two workarounds that were available: a `files` allowlist only works when the collision is tree-separable, and a rule-level `ignore` on `unresolved-edge` suppresses genuinely broken `sources:` paths along with the false ones. `keys` scopes edges only — metadata still captures the whole block.
- **`unresolved-edge` names a wrong resolution base** (#72). Link paths resolve relative to the declaring file, so a path written against the graph root resolves somewhere that does not exist and is reported as a target the author never wrote — which reads as a typo rather than a wrong base. The finding now carries a `hint` when the literal link text would resolve from the graph root, naming the cause and suggesting the rewrite. It is withheld for paths written `./`, `../`, or `/`, which are relative by intent. Findings render the hint as an indented line in text output and as a `hint` field in JSON. Doc-relative resolution is now stated in the README, the frontmatter parser reference, and the `drft init` template, none of which said it before.

## 0.10.0 (2026-06-24)

### Breaking changes

- **Dot-directories are now part of the graph.** The `fs` walk no longer skips hidden entries, so directories like `.github/` and `.claude/` and files like `.gitignore` become nodes. Only version-control stores (`.git`, `.hg`, `.svn`, `.jj`) are pruned, by name — `.git` matches whether it is a directory or a file (submodules and linked worktrees). Lockfiles regenerate with `drft lock` to capture the newly-visible nodes (#69).
- **Only committed ignore sources prune the walk.** drft previously inherited the `ignore` crate's defaults, applying your global gitignore, the per-clone `.git/info/exclude`, and `.gitignore` files in directories above the graph root. These are now disabled: only the in-root `.gitignore` plus the configured `ignore` globs affect traversal, so the graph depends solely on what is committed at the root and is reproducible across clones (#69).

## 0.9.1 (2026-06-05)

### Fixed

- **`drft impact` / `drft lock` path arguments resolve relative to the current directory** (#66). A project-relative path given from inside a subdirectory is now resolved against the current directory and converted to the graph-root-relative node key, instead of being matched verbatim — so the same file resolves whether given project-relative from a subdir or root-relative from the top, matching `git log <path>` behavior. On a miss, the error suggests the node whose key matches the given suffix (or lists candidates when the suffix is ambiguous).

## 0.9.0 (2026-06-05)

Directories and symlinks get a proper place in the graph, link edges learn where they live, and the `impact`/`check`/rules surface gets sharper.

### Breaking changes

- **`drft impact` requires a path.** Running `impact` with no argument is now a usage error (exit 2). It previously defaulted to the impact of all currently-stale sources, which conflated a structural query with a lock-derived one. The drift blast-radius use case is deferred, not abandoned.
- **Symlinks are untrackable indirection.** The `fs` walk no longer follows symlinks: a symlink is a leaf node with an edge to its target, and is never hashed — staleness propagates through the edge to the target. Lockfiles that recorded symlink hashes regenerate with `drft lock`. This also closes a leak where a symlink to a directory outside the graph root pulled outside files into the graph as nodes.

### New

- **Directory nodes.** The `fs` walk emits a node per directory (typed `directory`, hash-less). A link to an existing directory now resolves instead of flagging `unresolved-edge`; a link to a missing one still flags. Directories are never hashed, locked, or flagged `detached-node`.
- **Link line numbers.** Markdown and frontmatter link edges record the 1-based source line(s) where the link appears as `lines` metadata — surfaced in `drft graph`, in `drft impact` fix instructions (`review guide.md:3,5 …`), and on `drft check` edge findings (`README.md:50 → src/lib.rs`, including `unresolved-edge`). Line numbers are graph-only and never locked, so a link moving lines is not drift.
- **Global `[rules].ignore`.** An `ignore` set directly under `[rules]` applies to every rule, unioned with each rule's own. Unlike the top-level `ignore`, matched paths stay in the graph — links to them resolve and they keep drift hashes — so you can stop validating a group you depend on but don't own while keeping the transitive-staleness signal on your own files.

### Changed

- **Frontmatter YAML engine** switched from `serde_yml` (a continuation of the unmaintained `serde_yaml`) to `saphyr` (maintained, pure-safe Rust, with source spans — the source of frontmatter line numbers). Metadata output is unchanged. Malformed frontmatter is now skipped silently instead of printing a YAML warning — drft checks link drift, not YAML validity.

## 0.8.0 (2026-06-04)

Rebuilt on a set-of-graphs substrate with an explicit composition step. drft now models a directory as a set of independent JGF graphs of bare-path nodes — `fs` (a node per file, typed and hashed), `markdown` (link edges), and `frontmatter` (edges plus metadata) — that a `compose` step merges by path. The `impact → edit → check → lock` loop is unchanged.

### Breaking changes

- **Config schema reshaped.** `drft.toml` is now `ignore` + `[graphs.*]` (each with a `parser` and `files` globs) + `[rules.*]` (severity, ignore). `include`, `exclude`, and `[parsers.*]` are removed. The graph root is the directory containing `drft.toml`.
- **Lockfile format changed.** `drft.lock` is path-keyed with a node hash and nested per-edge target hashes, no version field. Old lockfiles report as unparseable and point at `drft lock` to regenerate.
- **Command surface rebuilt.** The surface is `init`, `graph` (composed by default, `--raw` for the raw graph set), `impact` (with `--depth` and `--direction`), `check`, and `lock` (bulk and scoped). The `parse`, `report`, and `config` commands are removed.
- **Rule set is drift-focused.** Rules are `stale-node`, `stale-edge`, `new-edge`, `removed-edge`, `removed-node`, `unresolved-edge`, and `detached-node`. The structural-hygiene rules (`directed-cycle`, `fragmentation`, `schema-violation`, `symlink-edge`) are removed; cycles are now permitted.
- **No migration path.** Pre-v1, this is a clean break — old `drft.toml`/`drft.lock` formats are not migrated.

### New

- **Set-of-graphs substrate** — `fs` is the base graph that walks every file, types it (`file`/`symlink`), and is the only graph drft auto-hashes. `markdown` and `frontmatter` add edges and metadata over the same paths.
- **Composition by path** — `compose` merges the graph set: each graph's facts nest under `@<graph>` with a `_graphs` provenance list. Resolution is namespace presence — a path with no `@fs` block is unresolved.
- **`drft graph --raw`** — emit the uncomposed graph set as JGF `{"graphs": [...]}` alongside the composed default.
- **`drft init`** — scaffold a `drft.toml` for a new graph root.

### Removed

- The analyses and metrics subsystem, custom subprocess parsers and rules, the criterion benchmark harness, and the v0.7 docs and examples for those features.

## 0.7.0 (2026-04-12)

Included vs referenced nodes — every edge target is a node. `include` controls what drft reads and hashes, not what exists in the graph.

### Breaking changes

- **Node model redesigned.** Every edge target is a node. Included nodes (`included: true`) match `include` patterns — drft reads, hashes, and manages them. Referenced nodes (`included: false`) are edge targets drft knows about but doesn't manage.
- **`NodeType` replaced.** Nodes carry `type` from stat: `file`, `directory`, `symlink`, `uri`, or `null` (broken link). Type is intrinsic — a file outside `include` is still `type: "file"`.
- **`boundary-edge` rule removed.** The containment concept it encoded is handled by the included/referenced model.
- **`dangling-edge` rule renamed to `unresolved-edge`.** Configs using the old name will see an "unknown rule" warning. Rename to `unresolved-edge` in `drft.toml`.
- **`drft graph --format json`**: nodes carry `type` and `included` in metadata. Edges are simple (`source`, `target`, `parser`). No `target_kind` on edges, no `target_properties` at graph level. Lockfile entries no longer carry `type`. Existing lockfiles need regeneration with `drft lock`.
- **Nested-graph machinery removed.** `[interface]` section, `is_graph` flag, `child_graphs` tracking, `--recursive` / `--max-depth` flags on `lock`/`check`/`graph`/`config show`.
- **Glob patterns use shell semantics.** `*` matches a single path component (not `/`), `**` crosses directories. The default include changed from `["*.md"]` to `["**/*.md"]`. Parser `files` patterns like `["*.md"]` should become `["**/*.md"]`.

### New

- **Included vs referenced nodes** — `include` controls what drft reads and hashes, not what exists in the graph. Every edge target gets a node with `type` from stat and `included` from scope.
- **Symlinks are filesystem edges** — symlinks in `include` get an edge to their resolved target with `parser: "filesystem"`. The symlink node has `type: "symlink"`.
- **Symlink hash policy** — symlinks matching `include` become nodes, but drft only hashes content when the canonical target is also in `include`. Otherwise `hash = null`.
- **Literal include path fallback** — `include` paths with no glob characters (e.g., `.claude/settings.json`) are checked directly on disk when the walker misses them due to gitignore directory exclusion.
- **`docs/discovery.md`** — documents include/exclude patterns, glob semantics, and gitignore interaction.
- **Examples tracked in root graph** — example READMEs are nodes with `sources:` frontmatter linking to the docs they illustrate.

### Fixed

- `drft impact <path>` works on any file under a graph root, even when an unrelated `drft.toml` lives in a subdirectory.
- `monorepo` example removed (demonstrated nested graphs, which no longer exist).

## 0.6.1 (2026-04-08)

Edge detection hardening — proper URI validation and frontmatter parsing, full JGF export.

### Fixes

- **False positive URI detection** — `is_uri` replaced hand-rolled RFC 3986 scheme check with the `url` crate (WHATWG URL Standard). YAML values like `name: foo bar` no longer match as URIs.
- **Frontmatter link extraction** — replaced line-by-line string splitting with `serde_yml` tree walking. YAML mapping keys within lists (e.g., `- name: foo bar`) are correctly ignored — only values are examined.
- **Extension heuristic cap** — bumped from 4 to 6 characters, covering `.swift`, `.proto`, `.patch`, `.class`, and similar.

### New features

- **Full JGF export** — `drft graph --format json` now includes all internal graph data: node `graph` membership, `is_graph` flag, parser metadata (e.g., frontmatter YAML payload), and graph-level `interface` and `target_properties` in `graph.metadata`.

## 0.6.0 (2026-04-08)

Node/edge model refinement — scope as a first-class concept, JGF compliance, directory traversal prevention.

### Breaking changes

- **`External` node type narrowed** — only URLs are `External`. Files discovered via edges (outside `include`, in child graphs, `../` targets) are `File` with `included: false`.
- **JSON graph output follows JGF v2.0** — `parser` moved from top-level edge field to `edge.metadata.parser`. `internal` computed in `edge.metadata.internal`. Node metadata includes `included`.
- **Degree counts all edges** — `orphan-node` no longer produces false positives for files linking only to URLs or directories.
- **Lockfile node types changed** — nodes previously typed `"external"` for on-disk files are now `"file"`. Requires `drft lock` after upgrade.

### New features

- **`included: bool` on nodes** — marks whether a node was matched by `include` during discovery. Available in JSON output and to custom rules.
- **`graph.is_internal_edge()`** — derived from node `included` state. Structural analyses scope to included nodes and internal edges.
- **`drft --version` / `drft -V`** — version output support.
- **Frontmatter parser emits URIs** — URLs in YAML frontmatter produce External edges instead of being silently dropped.
- **Improved frontmatter link detection** — `has_file_extension` replaced with `is_link_candidate`: rejects prose with spaces, abbreviations (`e.g.`), version numbers (`v2.0`).

### Security

- **Directory traversal prevention** — all filesystem access gated by canonical path verification. Targets outside the graph root (via `../`, symlinks, absolute paths) get nodes but no content is read or hashed. Included files that resolve outside root via symlinks produce a warning.

### Fixes

- **`drft init` template** — `[interface]` section uses `files` (not `nodes`).
- **Metrics scope** — cyclomatic complexity and redundant edge ratio use internal edges consistently.

## 0.5.2 (2026-04-06)

Parser-scoped rules and frontmatter improvements.

### Features

- **Per-rule parser scoping** — rules can scope to specific parsers via `parsers = ["frontmatter"]` in config. The rule evaluates against a filtered graph containing only edges from the named parsers, distinguishing structural dependencies from navigation links.
- **`--parser` flag on `graph` and `impact`** — filter edges by parser for ad-hoc exploration. `drft graph --parser frontmatter` shows only frontmatter edges.
- **`Graph::filter_by_parsers()`** — new graph primitive that produces a parser-filtered view while preserving all nodes.

### Fixes

- **Frontmatter parser detects same-directory references** — `sources: [setup.md]` is now extracted as a link. Previously required a path separator (`./setup.md` or `dir/setup.md`).
- **Unknown parser names in rule config produce warnings** — a typo in `parsers = ["fronmatter"]` now warns instead of silently running against an empty graph.
- **Sorted parser names in error messages** — `--parser nonexistent` error output is deterministic.

## 0.5.1 (2026-04-01)

Post-v0.5 audit — simplify graph, enforce frontmatter, remove noisy rules.

### Breaking changes

- **Removed rules**: `fragility`, `layer-violation`, and `redundant-edge` flagged properties inherent to tree-shaped filesystems. The underlying analyses remain in `drft report`.
- **`orphan-node` semantics changed** — flags isolated nodes (in-degree 0 AND out-degree 0), not roots. Files with outbound links but no inbound links are entry points, not orphans.

### Changes

- **Frontmatter as dependency layer** — doc files use `sources:` YAML frontmatter instead of prose `## Source` sections. `schema-violation` enforces `required = ["sources"]` on `docs/**`.
- **Removed artificial READMEs** — directory index files in `src/`, `tests/`, `benches/`, and `docs/` subdirectories that existed only to satisfy drft rules. Graph went from 103 nodes / 181 edges to 80 / 118.
- **Simplified `drft.toml`** — removed all ignore rules (now zero), deduplicated config.
- **Rewrote README** — leads with the mental model (links create obligations, lockfile is a checkpoint, graphs nest like directories).
- **Added `docs/config.md`** — configuration reference with examples.
- **CI: `cargo bench --no-run`** — catches benchmark compilation failures.

## 0.5.0 (2026-03-31)

drft.toml as the sole graph marker — simpler mental model, no ordering constraints.

### Breaking changes

- **Require `drft.toml` to run** — `drft check`, `drft lock`, etc. exit 2 without a config file instead of silently applying defaults.
- **Child graph discovery by `drft.toml` only** — bare `drft.lock` no longer marks a graph boundary.
- **Directory nodes hashed from `drft.toml`** — parent tracks child config for staleness; no dependency on child lockfiles.
- **`Graph` node type replaced by `Directory`** — `NodeType::Graph` is now `NodeType::Directory` with an `is_graph` boolean. JSON output, lockfiles, and custom rule input use `"directory"` instead of `"graph"`.
- **Node `graph` field semantics expanded** — indicates graph membership: `"."` (local), `".."` (escape), child graph name, or `null` (not on filesystem). Replaces the previous "set only for child graph nodes" convention.
- **`[interface] nodes` renamed to `[interface] files`** — config and lockfile both changed. New `ignore` field for excluding interface paths.
- **`directory-edge` rule replaced by `untrackable-target`** — the config key changed; `directory-edge` is no longer recognized.
- **Child graph paths normalized** — no trailing slash (`"research"` not `"research/"`).
- **"Script" terminology renamed to "custom"** — "script parsers" and "script rules" are now "custom parsers" and "custom rules" in docs and source.

### New features

- **`drft config show`** — display the resolved configuration (defaults filled in). Supports `--format json` and `--recursive`.
- **Per-rule `files` scoping** — `[rules.<name>] files = ["docs/**"]` restricts which nodes a rule evaluates, complementing the existing `ignore` field.

### Fixes

- **Directory staleness detection** — `compute_current_hash` was hashing `drft.lock` while `build_graph` hashed `drft.toml`, causing child graphs to always appear stale.
- **Interface file promotion** — now honors child's `exclude` and interface `ignore` patterns.
- **`untrackable-target` rule** — restored with updated message ("add a drft.toml" instead of "create a lockfile").

## 0.4.0 (2026-03-31)

Graph model redesign — explicit graph declaration, pure rules, parser metadata, and enriched impact analysis.

### Breaking changes

- **Graph declaration**: `include`/`exclude` replaces implicit parser-glob union. `ignore` renamed to `exclude`.
- **Node types**: `Source` → `File`, `Resource` removed. Three types: File, External, Graph.
- **Rule renames**: `broken-link` → `dangling-edge`, `cycle` → `directed-cycle`, `containment` → `boundary-violation`, `encapsulation` → `encapsulation-violation`, `orphan` → `orphan-node`, `indirect-link` → `symlink-edge`, `directory-link` → `directory-edge`.
- **Parser contract**: `glob` replaced by `files` (array of globs), `types` replaced by `options` (arbitrary structured data). Parsers return raw link strings — graph builder owns normalization.
- **Edge model simplified**: `RawLink`/`EdgeType` removed. Edge = `{ source, target, link?, parser }`.
- **RuleContext**: reduced to `{ graph: &EnrichedGraph, options }`. No filesystem access, no config.
- **Lockfile**: regenerated with new node types.

### New features

- **`drft parse`** command: raw parser output for debugging script parsers and the options envelope protocol.
- **Frontmatter parser**: standalone built-in parser for YAML frontmatter (links + structured metadata).
- **Schema-violation rule**: validates node metadata against glob-scoped schemas with required/allowed fields. First consumer of parser metadata and rule options.
- **Impact-radius analysis**: per-node blast zone (transitive dependents, depth, direct count).
- **Enriched `drft impact`**: output annotated with depth, impact_radius, and betweenness; sorted by review priority.
- **Rule options**: `[rules.<name>.options]` for arbitrary structured data passed through to rules.
- **Parser options**: `[parsers.<name>.options]` passed to script parsers as JSON envelope on stdin.
- **Script rule enrichment**: script rules receive `{ graph, options }` with all 12 analyses.

### Fixes

- Replace deprecated `serde_yaml` with maintained `serde_yml` fork.
- Deterministic metadata merge across parser namespaces (sorted by key).
- Warning on invalid glob patterns in schema-violation options.
- `drft graph --dot` replaces `--format dot` (DOT output is graph-only).

## 0.3.0 (2026-03-30)

Major architecture overhaul: drft is now a structural integrity checker for any linked file system, not just markdown.

### Breaking changes

- Config format: unified `[parsers]` and `[rules]` sections replace prior layout
- Lockfile v2: nodes + hashes only, no edges
- `scope` terminology renamed to `graph` throughout

### New features

- **Configurable parsers**: built-in markdown parser + script-based parsers via `command` field
- **Batch script parsers**: one process per parser instead of one per file (PR #19)
- **Rust doc comment parser**: links source files to docs via `parse-rust.sh`
- **`drft report`** (unstable): unified command for 11 graph analyses and 15 scalar health metrics — run all with `drft report`, filter by name with `drft report depth orphan_ratio`
- **Custom analyses and custom metrics** via external scripts
- **Criterion benchmarks** for the full pipeline

### Rules

- New: `fragmentation`, `layer-violation`, `redundant-edge`
- `stale` rule now defaults to error severity
- Rules refactored to consume analysis results

### Fixes

- Wikilink/frontmatter parsers skip inline code spans and code blocks
- Ignore patterns now apply to child graph detection
- Dropped lockfile version migration check

## 0.2.1 (2026-03-29)

- Fix #9: boundary-violation rule now catches `../` edges escaping graph boundary
- Fix #11: custom rule commands resolve relative to config file, not CWD
- Fix #8: required-frontmatter example adds file exemptions (SKIP_NAMES)
- `lockfile-outdated` rule: `drft check` detects when lockfile doesn't match current graph
- Config inheritance: child graphs without `drft.toml` inherit from nearest ancestor
- Interface persisted in `drft.toml`: `[interface]` section is source of truth
- Failed custom rules now surface as diagnostics in JSON output

## 0.2.0 (2026-03-29)

- `--rule` filtering now works for custom rules
- `npx drft` documented for npm-based projects
- New custom rule examples: required-frontmatter, max-depth

## 0.1.3 (2026-03-29)

- Fix npm package downloading binaries from wrong release version

## 0.1.2 (2026-03-29)

- Add `lockfile-outdated` rule: `drft check` detects when lockfile doesn't match current graph
- Config inheritance: child graphs without `drft.toml` inherit from nearest ancestor
- Persist interface in `drft.toml`: `[interface]` section is the source of truth
- Add `drft impact` command for transitive dependency analysis
- JSON summary envelope for `drft check --format json`
- Structured JSON errors on stderr when `--format json` is set
- JSON Graph Format (JGF) output for `drft graph`
- Custom script rules via `[custom-rules]` in config
- Per-rule path ignores via `[ignore-rules]` in config
- `--max-depth` flag for recursive operations
- `--watch` mode for `drft check`
- Colored terminal output
- Diagnostics include `fix` field with actionable instructions
- Direct + transitive staleness differentiation
- `.gitignore` respect via `ignore` crate
- Lockfile version checking
- Fixed: email links no longer flagged as broken links
- Fixed: frontmatter parser rejects YAML objects/arrays/quoted strings
- Fixed: cycle detection panic on DFS root nodes
- Fixed: untrackable-target rule (was directory-edge) skips Graph nodes
- Fixed: ignored files detected as "excluded by ignore pattern" in dangling-edge

## 0.1.1 (2026-03-28)

- Fixed npm postinstall binary download
- Added CI and automated publish workflows

## 0.1.0 (2026-03-28)

Initial release.

### Commands

- `drft init` -- create default config
- `drft lock` -- snapshot file hashes and dependency graph
- `drft lock --check` -- verify lockfile is current (CI)
- `drft check` -- validate graph against rules
- `drft graph` -- export dependency graph (JSON Graph Format, DOT)
- `drft impact` -- show transitive dependents of given files
- `--recursive` flag for lock, check, and graph
- `--max-depth` flag to limit recursive depth
- `--watch` flag for check

### Rules

- `dangling-edge` -- missing edge targets, including files excluded by ignore patterns
- `boundary-violation` -- edges escaping graph boundary
- `directed-cycle` -- circular dependencies
- `untrackable-target` -- directory targets with no lockfile
- `encapsulation-violation` -- edges into child graph's non-interface files
- `symlink-edge` -- symlink targets
- `orphan-node` -- nodes with no inbound edges
- `stale` -- dependencies changed since last lock (direct + transitive)

### Features

- 6 link source types: inline, reference, autolink, image, frontmatter, wikilink
- 4 node types: Source, Resource, External, Graph
- BLAKE3 content hashing (`b3:` prefix)
- Hierarchical graphs with child-graph projection
- Interface support for child graphs
- `.gitignore` respect
- Per-rule path ignores (`[ignore-rules]`)
- Custom rules via external scripts (`[custom-rules]`)
- Colored terminal output (`--color`)
- JSON diagnostics with `fix` field and summary envelope for LLM workflows
- JSON Graph Format output for graph export
- Lockfile version checking (forward-compatible)

### Distribution

- Cargo: `cargo install drft-cli`
- npm: `npm install drft-cli`
- GitHub Releases: prebuilt binaries for macOS, Linux, and Windows

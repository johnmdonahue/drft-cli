mod common;
use common::drft_bin;
use std::fs;
use tempfile::TempDir;

#[test]
fn impact_shows_transitive_dependents() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "[setup](setup.md)").unwrap();
    fs::write(dir.path().join("setup.md"), "[config](config.md)").unwrap();
    fs::write(dir.path().join("config.md"), "# Config").unwrap();

    // Transitive reach is `--depth all` now that the default is one hop.
    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "impact",
            "config.md",
            "--depth",
            "all",
        ])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("setup.md"), "setup.md depends on config.md");
    assert!(
        stdout.contains("index.md"),
        "index.md transitively depends on config.md"
    );
    assert!(output.status.success());
}

#[test]
fn impact_defaults_to_one_hop() {
    // The question asked at an edit is "what names this file directly" — each hit
    // a promise someone wrote down. `index.md` sits a hop further back and is
    // counted, not enumerated.
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "[setup](setup.md)").unwrap();
    fs::write(dir.path().join("setup.md"), "[config](config.md)").unwrap();
    fs::write(dir.path().join("config.md"), "# Config").unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "impact", "config.md"])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("setup.md"),
        "direct dependent, got: {stdout}"
    );
    assert!(
        !stdout.contains("index.md"),
        "depth-2 node should not be enumerated by default, got: {stdout}"
    );
    assert!(output.status.success());
    // The wider set is still signalled rather than hidden, and only while there
    // is one.
    assert!(
        stdout.contains("1 more node beyond --depth 1; widen with --depth all\n"),
        "{stdout}"
    );
    assert_eq!(impact_json(dir.path(), &["config.md"])["beyond_depth"], 1);
    let v = impact_json(dir.path(), &["config.md", "--depth", "all"]);
    assert_eq!(v["beyond_depth"], 0, "{v}");
    let setup = entry(&v, "setup.md");
    assert!(setup.get("impact_radius").is_none(), "{v}");
    assert!(setup.get("betweenness").is_none(), "{v}");
    // Outbound counts what lies past the bound in its own direction.
    let out = impact_json(dir.path(), &["index.md", "--direction", "outbound"]);
    assert_eq!(out["beyond_depth"], 1, "{out}");
    fs::write(dir.path().join("root.md"), "[index](index.md)").unwrap();
    let two = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "impact", "config.md"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&two.stdout)
            .contains("2 more nodes beyond --depth 1; widen with --depth all\n"),
        "{}",
        String::from_utf8_lossy(&two.stdout)
    );
    fs::remove_file(dir.path().join("root.md")).unwrap();
    let all = drft_bin()
        .args(["-C", dir.path().to_str().unwrap()])
        .args(["impact", "config.md", "--depth", "all"])
        .output()
        .unwrap();
    assert!(!String::from_utf8_lossy(&all.stdout).contains("beyond --depth"));
    // Nothing past the bound at the default depth either: `index.md` is the end.
    let edge = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "impact", "setup.md"])
        .output()
        .unwrap();
    let edge = String::from_utf8_lossy(&edge.stdout);
    assert!(edge.contains("index.md"), "{edge}");
    assert!(!edge.contains("beyond --depth"), "{edge}");
}

#[test]
fn impact_depth_zero_is_a_usage_error() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "# Index").unwrap();

    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "impact",
            "index.md",
            "--depth",
            "0",
        ])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2), "usage errors exit 2");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--depth all"), "got: {stderr}");
}

#[test]
fn impact_json_format() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "[setup](setup.md)").unwrap();
    fs::write(dir.path().join("setup.md"), "# Setup").unwrap();

    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "--format",
            "json",
            "impact",
            "setup.md",
        ])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).expect("valid JSON");
    assert_eq!(v["total"], 1);
    assert_eq!(v["impacted"][0]["node"], "index.md");
    assert!(v["impacted"][0]["fix"].as_str().is_some());
    assert!(output.status.success());
}

/// `drft impact` requires a subject; with no path it is a usage error (exit 2).
#[test]
fn impact_requires_a_subject() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "# Hello").unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "impact"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
}

/// A scoped `drft lock <path>` refreshes only that node, leaving the rest of the
/// lockfile intact.
#[test]
fn scoped_lock_refreshes_only_one_node() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "[setup](setup.md)").unwrap();
    fs::write(dir.path().join("setup.md"), "# Setup").unwrap();

    drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "--all"])
        .output()
        .unwrap();

    // Edit both files, then scope-lock only setup.md.
    fs::write(dir.path().join("setup.md"), "# Setup (edited)").unwrap();
    fs::write(dir.path().join("index.md"), "[setup](setup.md) edited").unwrap();
    drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "setup.md"])
        .output()
        .unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "check"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    // setup.md was re-locked, so it is no longer a stale node.
    assert!(
        !stdout.contains("stale-node]: setup.md"),
        "setup.md should be re-locked, got: {stdout}"
    );
    // index.md was edited but not re-locked, so it is still stale.
    assert!(
        stdout.contains("stale-node]: index.md"),
        "index.md should remain stale, got: {stdout}"
    );
}

/// A file inside a subdirectory containing nested drft state remains resolvable
/// by `drft impact`; only the nested `.drft` directory is pruned from the parent.
/// subdirectory would have been treated as a child graph and the file
/// excluded from the parent's graph.
#[test]
fn impact_resolves_file_beside_nested_drft_state() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "[inner](nested/inner.md)").unwrap();

    let nested = dir.path().join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(common::config_path(&nested), common::DEFAULT_CONFIG).unwrap();
    fs::write(nested.join("inner.md"), "# Inner").unwrap();

    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "impact",
            "nested/inner.md",
        ])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "expected impact to resolve the nested file, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("index.md"),
        "expected index.md to show as a dependent of nested/inner.md: {stdout}"
    );
}

#[test]
fn impact_requires_the_exact_path_and_suggests_markdown() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "[setup](setup.md)").unwrap();
    fs::write(dir.path().join("setup.md"), "# Setup").unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "impact", "setup"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("did you mean \"setup.md\"?"),
        "expected a non-mutating correction, got: {stderr}"
    );
}

#[test]
fn impact_selects_an_exact_extensionless_node() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "[guide](guide)").unwrap();
    fs::write(dir.path().join("guide"), "# Extensionless").unwrap();
    fs::write(dir.path().join("guide.md"), "# Markdown").unwrap();

    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "--format",
            "json",
            "impact",
            "guide",
        ])
        .output()
        .unwrap();

    assert!(output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["seeds"], serde_json::json!(["guide"]));
}

/// A path argument resolves relative to the start directory, which is the
/// graph root: `.` and `..` segments normalize lexically before lookup.
#[test]
fn impact_resolves_path_relative_to_the_start_directory() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(
        dir.path().join("index.md"),
        "[model](projects/api/domain-model.md)",
    )
    .unwrap();
    let sub = dir.path().join("projects/api");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("domain-model.md"), "# Domain model").unwrap();

    // Run from the project directory without -C.
    let output = drft_bin()
        .current_dir(dir.path())
        .args(["impact", "./projects/web/../api/domain-model.md"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "expected the start-relative path to resolve, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("index.md"),
        "expected index.md as a dependent, got: {stdout}"
    );
}

/// A genuinely absent path errors (exit 2) and suggests a node whose key ends
/// with the given argument.
#[test]
fn impact_missing_path_suggests_suffix_match() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(
        dir.path().join("index.md"),
        "[model](projects/api/domain-model.md)",
    )
    .unwrap();
    let sub = dir.path().join("projects/api");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("domain-model.md"), "# Domain model").unwrap();

    // Bare filename from the root: can't resolve, but should suggest the match.
    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "impact",
            "domain-model.md",
        ])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("did you mean") && stderr.contains("projects/api/domain-model.md"),
        "expected a single suffix suggestion, got: {stderr}"
    );
}

/// Every seed argument that is neither a node nor a link target is named in the
/// one error, once each and with its own suggestion, and no result is written.
#[test]
fn impact_names_every_missing_seed_in_one_error() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "[setup](setup.md)").unwrap();
    fs::write(dir.path().join("setup.md"), "# Setup").unwrap();

    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "impact",
            "ghost.md",
            "setup.md",
            "index",
            "./ghost.md",
        ])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty(), "a result was written");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.lines().any(|line| line
            == "error: node not found: \"ghost.md\" — no such path under the graph root; \
                node not found: \"index\" — did you mean \"index.md\"?"),
        "got: {stderr}"
    );
}

/// A missing seed argument fails before `-` reads stdin, even when it comes
/// after the `-`, so a list that never closes cannot hold up an error the
/// arguments already settle.
#[test]
fn impact_fails_on_a_missing_argument_without_waiting_for_stdin() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("setup.md"), "# Setup").unwrap();

    let mut child = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "impact",
            "-",
            "ghost.md",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    // Hold stdin open for the whole wait.
    let _stdin = child.stdin.take();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if std::time::Instant::now() > deadline {
            child.kill().unwrap();
            panic!("impact waited for stdin before reporting a missing argument");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(2));
}

/// An ambiguous bare filename (same name under multiple dirs) lists the matches
/// rather than confidently suggesting an arbitrary one.
#[test]
fn impact_ambiguous_suffix_lists_matches() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(
        dir.path().join("index.md"),
        "[a](a/README.md) [b](b/README.md)",
    )
    .unwrap();
    for d in ["a", "b"] {
        fs::create_dir_all(dir.path().join(d)).unwrap();
        fs::write(dir.path().join(d).join("README.md"), "# Readme").unwrap();
    }

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "impact", "README.md"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("multiple matches")
            && stderr.contains("a/README.md")
            && stderr.contains("b/README.md"),
        "expected both matches listed, not a single guess, got: {stderr}"
    );
}

/// Run `drft impact` with `args`, feeding `stdin`, and return (exit code,
/// stdout, stderr).
fn impact_with_stdin(
    root: &std::path::Path,
    args: &[&str],
    stdin: &[u8],
) -> (Option<i32>, String, String) {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = drft_bin()
        .args(["-C", root.to_str().unwrap()])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A child that refuses before reading closes the pipe, so a failed write is
    // part of what some tests exercise, not a test failure.
    let _ = child.stdin.take().unwrap().write_all(stdin);
    let output = child.wait_with_output().unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// The working set an agent hands over: `doc.md` links `src.md` and `a.md`,
/// `other.md` links `doc.md` and the deleted `gone.md`.
fn working_set() -> TempDir {
    let dir = TempDir::new().unwrap();
    fs::write(
        common::config_path(dir.path()),
        "[graphs.markdown]\nparser = \"markdown\"\nfiles = [\"**/*.md\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("doc.md"),
        "# Doc\n\n[src](src.md)\n\n[a](./a.md#usage)\n",
    )
    .unwrap();
    fs::write(dir.path().join("src.md"), "# Src\n").unwrap();
    fs::write(dir.path().join("a.md"), "# A\n\n## Usage\n").unwrap();
    fs::write(
        dir.path().join("other.md"),
        "see [doc](doc.md)\n\n[gone](gone.md)\n",
    )
    .unwrap();
    dir
}

fn impact_json(root: &std::path::Path, args: &[&str]) -> serde_json::Value {
    let output = drft_bin()
        .args(["-C", root.to_str().unwrap(), "--format", "json", "impact"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn entry<'a>(v: &'a serde_json::Value, node: &str) -> &'a serde_json::Value {
    v["impacted"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["node"] == node)
        .unwrap_or_else(|| panic!("{node} not impacted: {v}"))
}

/// A file the caller changed that links another changed file still has to be
/// checked against it, so it is reported, marked as a seed.
#[test]
fn a_seed_linking_another_seed_is_reported_as_a_seed() {
    let dir = working_set();
    let v = impact_json(dir.path(), &["src.md", "doc.md"]);
    let doc = entry(&v, "doc.md");
    assert_eq!(doc["seed"], true);
    assert_eq!(doc["depth"], 1);
    assert_eq!(doc["edges"][0]["target"], "src.md");
    assert_eq!(entry(&v, "other.md")["seed"], false);
}

/// A dependent linking two changed files names both, each with its link as
/// written.
#[test]
fn a_dependent_of_two_seeds_names_every_link() {
    let dir = working_set();
    let v = impact_json(dir.path(), &["src.md", "a.md"]);
    assert_eq!(v["total"], 1);
    let edges = &entry(&v, "doc.md")["edges"];
    assert_eq!(
        edges,
        &serde_json::json!([
            { "source": "doc.md", "target": "a.md", "links": [{ "line": 5, "written": "./a.md#usage" }] },
            { "source": "doc.md", "target": "src.md", "links": [{ "line": 3, "written": "src.md" }] }
        ])
    );
}

/// A deleted file still linked from the graph is a seed: the files linking it
/// are its dependents, and the dangling link is reported beside them.
#[test]
fn a_deleted_path_seeds_the_files_still_linking_it() {
    let dir = working_set();
    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "impact", "gone.md"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("other.md:3 → gone.md (depth 1)\n"),
        "{stdout}"
    );
    let v = impact_json(dir.path(), &["gone.md"]);
    assert_eq!(
        entry(&v, "other.md")["fix"],
        "gone.md is not in the graph, so other.md:3 links a path drft cannot resolve — repair or remove each link to it, or restore the file, unless the path is excluded from the graph on purpose"
    );
    assert!(
        stdout.contains("warn[unresolved-edge]: other.md:3 → gone.md"),
        "{stdout}"
    );
}

/// A rename passed as both paths: the old one seeds the files still linking it,
/// and the new one is accepted with nothing linking it yet.
#[test]
fn a_rename_passed_as_both_paths_reports_the_stale_link() {
    let dir = working_set();
    fs::rename(dir.path().join("src.md"), dir.path().join("source.md")).unwrap();
    let v = impact_json(dir.path(), &["src.md", "source.md"]);
    assert_eq!(v["seeds"], serde_json::json!(["src.md", "source.md"]));
    assert_eq!(entry(&v, "doc.md")["edges"][0]["target"], "src.md");
}

/// `-` reads newline- or NUL-separated paths from stdin, so another tool's list
/// composes. A listed path outside the graph is skipped and named in a hint; an
/// argument with the same problem still exits 2.
#[test]
fn stdin_paths_compose_and_unmatched_ones_are_hinted() {
    let dir = working_set();
    fs::write(dir.path().join("my notes.md"), "[src](src.md)\n").unwrap();
    for input in [
        &b"not/here.md\n\nsrc.md\r\n"[..],
        &b"src.md\0not/here.md\0"[..],
    ] {
        let (code, stdout, stderr) = impact_with_stdin(dir.path(), &["impact", "-"], input);
        assert_eq!(code, Some(0), "{stderr}");
        assert!(stdout.contains("doc.md:3 → src.md"), "{stdout}");
        assert!(stdout.contains("my notes.md:1 → src.md"), "{stdout}");
        assert!(
            stderr.contains("hint[unmatched-stdin-path]: not/here.md"),
            "{stderr}"
        );
    }
    // NUL-separated input is taken verbatim: a trailing CR is part of the name.
    let (code, stdout, stderr) = impact_with_stdin(dir.path(), &["impact", "-"], b"src.md\r\0");
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stdout.contains("no dependents found"), "{stdout}");
    assert!(
        stderr.contains("hint[unmatched-stdin-path]: src.md\\r"),
        "{stderr}"
    );
    let (code, _, stderr) =
        impact_with_stdin(dir.path(), &["impact", "-", "not/here.md"], b"src.md\n");
    assert_eq!(
        code,
        Some(2),
        "an argument keeps the exact-path contract: {stderr}"
    );

    let (code, stdout, stderr) = impact_with_stdin(dir.path(), &["impact", "-"], b"my notes.md\n");
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stdout.contains("no dependents found"), "{stdout}");
    assert!(
        !stderr.contains("unmatched-stdin-path"),
        "a path with a space matches: {stderr}"
    );
}

/// The configuration and the seeds cannot share one stdin stream.
#[test]
fn stdin_config_and_stdin_seeds_are_refused_together() {
    let dir = working_set();
    let (code, _, stderr) = impact_with_stdin(
        dir.path(),
        &["--config", "-", "impact", "-"],
        b"[graphs.markdown]\nparser = \"markdown\"\nfiles = [\"**/*.md\"]\n",
    );
    assert_eq!(code, Some(2), "{stderr}");
    assert!(stderr.contains("both read stdin"), "{stderr}");
}

/// Text writes every row as the link runs, file holding the link first, in every
/// direction, and a link's fragment follows in brackets. A link between two seeds
/// says both ends were passed in, and prints once when both entries carry it.
#[test]
fn text_rows_follow_the_link() {
    let dir = working_set();
    let run = |args: &[&str]| {
        let output = drft_bin()
            .args(["-C", dir.path().to_str().unwrap(), "impact"])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let inbound = run(&["a.md"]);
    assert!(
        inbound.contains("doc.md:5 → a.md [#usage] (depth 1)\n"),
        "{inbound}"
    );
    let outbound = run(&["doc.md", "--direction", "outbound"]);
    assert!(
        outbound.contains("doc.md:5 → a.md [#usage] (depth 1)\n"),
        "{outbound}"
    );
    // A fragment-shaped frontmatter value is a whole target, not a fragment.
    fs::write(
        common::config_path(dir.path()),
        "[graphs.markdown]\nparser = \"markdown\"\nfiles = [\"**/*.md\"]\n[graphs.fm]\nparser = \"frontmatter\"\nfiles = [\"**/*.md\"]\nedge_keys = [\"sources\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("note.md"),
        "---\nsources: \"#overview\"\n---\n",
    )
    .unwrap();
    let hash = run(&["note.md", "--direction", "outbound"]);
    assert!(hash.contains("note.md:2 → #overview (depth 1"), "{hash}");
    let both = run(&["doc.md", "src.md", "--direction", "both"]);
    assert_eq!(
        both.matches("doc.md:3 → src.md (depth 1, both passed in)\n")
            .count(),
        1,
        "{both}"
    );
    let json: serde_json::Value = serde_json::from_str(&run(&[
        "doc.md",
        "src.md",
        "--direction",
        "both",
        "--format",
        "json",
    ]))
    .unwrap();
    let seeds: Vec<_> = json["impacted"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["seed"] == true)
        .collect();
    assert_eq!(seeds.len(), 2, "{json}");
    for entry in seeds {
        assert_eq!(
            entry["fix"],
            "doc.md:3 links src.md — both ends were passed in, so check doc.md and src.md against each other",
            "{json}"
        );
    }
}

fn impact_stderr(root: &std::path::Path, args: &[&str]) -> String {
    let output = drft_bin()
        .args(["-C", root.to_str().unwrap(), "impact"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Walking inbound, every file no graph parses is named whatever the seeds, since
/// any of them may link a parsed seed and its links cannot appear. JSON counts
/// them in every direction, so 0 means every file was read.
#[test]
fn files_no_graph_parses_are_named_walking_inbound() {
    let dir = working_set();
    let quiet = impact_stderr(dir.path(), &["src.md"]);
    assert!(!quiet.contains("unparsed"), "{quiet}");
    assert_eq!(impact_json(dir.path(), &["src.md"])["unparsed"], 0);

    fs::write(dir.path().join("todo.txt"), "[src](src.md)\n").unwrap();
    let inbound = impact_stderr(dir.path(), &["src.md"]);
    assert!(
        inbound.contains(
            "hint[unparsed-files]: no configured graph's `files` globs match 1 file (todo.txt), so links written in it cannot appear in this result\n  next: search those files directly, for example with grep, for references to the seeds or to the files listed, and read any listed one for its own references"
        ),
        "{inbound}"
    );
    // With no seed, there is nothing for those files to link.
    let mut child = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "impact", "-"])
        .stdin(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdin.take());
    let output = child.wait_with_output().unwrap();
    let empty = String::from_utf8_lossy(&output.stderr);
    assert!(empty.contains("hint[no-stdin-paths]"), "{empty}");
    assert!(!empty.contains("unparsed-files"), "{empty}");
    let v = impact_json(dir.path(), &["src.md"]);
    assert_eq!(v["unparsed"], 1, "{v}");
    assert_eq!(v["hints"][0]["name"], "unparsed-files", "{v}");
    assert!(v["hints"][0]["locus"].is_null(), "{v}");
    // Outbound, another file's links are never followed, so only the count is left.
    let v = impact_json(dir.path(), &["src.md", "--direction", "outbound"]);
    assert_eq!(v["unparsed"], 1, "{v}");
    assert_eq!(v["hints"], serde_json::json!([]), "{v}");
    let both = impact_json(dir.path(), &["src.md", "--direction", "both"]);
    assert_eq!(both["hints"][0]["name"], "unparsed-files", "{both}");

    // A long list names the first few and counts the rest. A directory is never
    // a file a graph would read.
    for name in ["a.rs", "b.rs", "c.rs", "d.rs", "e.rs"] {
        fs::write(dir.path().join(name), "\n").unwrap();
    }
    fs::create_dir(dir.path().join("sub")).unwrap();
    fs::write(dir.path().join("sub/note.md"), "# Note\n").unwrap();
    let v = impact_json(dir.path(), &["src.md"]);
    assert_eq!(v["unparsed"], 6, "{v}");
    let message = v["hints"][0]["message"].as_str().unwrap();
    assert!(
        message.starts_with(
            "no configured graph's `files` globs match 6 files (a.rs, b.rs, c.rs, d.rs, e.rs, and 1 more), so links written in them"
        ),
        "{message}"
    );
}

/// A seed no graph parses is named among the unparsed files only when another
/// seed could be what it links, since no file is its own neighbour. Walking
/// outbound, its own links are what is missing, so `unparsed-seed` names it
/// while it is in the graph.
#[test]
fn an_unparsed_seed_is_named_for_what_it_could_link() {
    let dir = working_set();
    fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
    let alone = impact_stderr(dir.path(), &["lib.rs"]);
    assert!(!alone.contains("unparsed"), "{alone}");
    assert_eq!(impact_json(dir.path(), &["lib.rs"])["unparsed"], 1);

    let beside = impact_stderr(dir.path(), &["lib.rs", "src.md"]);
    assert!(
        beside.contains(
            "hint[unparsed-files]: no configured graph's `files` globs match 1 file (lib.rs)"
        ),
        "{beside}"
    );
    assert!(!beside.contains("unparsed-seed"), "{beside}");

    let outbound = impact_stderr(dir.path(), &["lib.rs", "--direction", "outbound"]);
    assert!(
        outbound.contains("hint[unparsed-seed]: lib.rs (no configured graph parses this file, so links written in it cannot appear in this result)\n  next: read this file for its references directly"),
        "{outbound}"
    );
    assert!(!outbound.contains("unparsed-files"), "{outbound}");
    // A parsed seed has links of its own to show.
    let parsed = impact_stderr(dir.path(), &["src.md", "--direction", "outbound"]);
    assert!(!parsed.contains("unparsed-seed"), "{parsed}");

    let both = impact_stderr(dir.path(), &["lib.rs", "src.md", "--direction", "both"]);
    assert!(both.contains("match 1 file (lib.rs)"), "{both}");
    assert_eq!(both.matches("hint[unparsed-seed]: ").count(), 1, "{both}");
    assert!(both.contains("hint[unparsed-seed]: lib.rs ("), "{both}");

    // A deleted seed has no links of its own left to miss, and is no file in the
    // graph.
    fs::write(dir.path().join("doc.md"), "[old](old.rs)\n").unwrap();
    let deleted = impact_stderr(dir.path(), &["old.rs", "--direction", "both"]);
    assert!(!deleted.contains("unparsed-seed"), "{deleted}");
    assert!(!deleted.contains("old.rs)"), "{deleted}");
}

/// Each path that is not in the graph gets its own clause, carrying the lines of
/// its own links.
#[test]
fn each_absent_target_carries_its_own_lines() {
    let dir = working_set();
    fs::write(
        dir.path().join("list.md"),
        "[one](gone1.md)\n\n[two](gone2.md)\n",
    )
    .unwrap();
    let v = impact_json(dir.path(), &["gone1.md", "gone2.md"]);
    let fix = entry(&v, "list.md")["fix"].as_str().unwrap().to_string();
    assert!(
        fix.starts_with("gone1.md is not in the graph, so list.md:1 links"),
        "{fix}"
    );
    assert!(
        fix.contains("; gone2.md is not in the graph, so list.md:3 links"),
        "{fix}"
    );
}

/// An empty list reads as no dependents, which is also what a failed upstream
/// command produces, so it says so.
#[test]
fn empty_stdin_is_hinted() {
    let dir = working_set();
    let (code, stdout, stderr) = impact_with_stdin(dir.path(), &["impact", "-"], b"");
    assert_eq!(code, Some(0));
    assert!(stdout.contains("no dependents found"), "{stdout}");
    assert!(stderr.contains("hint[no-stdin-paths]"), "{stderr}");
}

/// A non-UTF-8 filename becomes a lossy node key in the walk, and the same bytes
/// on stdin must find that node rather than be skipped. Linux only: APFS refuses
/// such names.
#[cfg(target_os = "linux")]
#[test]
fn a_non_utf8_stdin_path_matches_its_node() {
    use std::os::unix::ffi::OsStrExt;
    let dir = working_set();
    let name = std::ffi::OsStr::from_bytes(b"bad\xff.md");
    fs::write(dir.path().join(name), "# Bad\n").unwrap();
    let (code, _, stderr) = impact_with_stdin(dir.path(), &["impact", "-"], b"bad\xff.md\n");
    assert_eq!(code, Some(0));
    assert!(!stderr.contains("unmatched-stdin-path"), "{stderr}");
}

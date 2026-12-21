mod common;
use common::drft_bin;
use serde_json::Value;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

/// A graph with a plain root doc and a `docs/` subtree whose files carry
/// frontmatter, one with a `purpose` key and one without.
fn fixture() -> TempDir {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "# Index, no frontmatter").unwrap();

    let docs = dir.path().join("docs");
    fs::create_dir_all(docs.join("sub")).unwrap();
    fs::write(
        docs.join("a.md"),
        "---\npurpose: explains a\nstatus: draft\n---\n\n# A",
    )
    .unwrap();
    fs::write(docs.join("b.md"), "---\nstatus: final\n---\n\n# B").unwrap();
    fs::write(
        docs.join("sub").join("c.md"),
        "---\npurpose: explains c\n---\n\n# C",
    )
    .unwrap();
    dir
}

fn nodes_json(dir: &Path, extra: &[&str]) -> Value {
    let mut args = vec!["-C", dir.to_str().unwrap(), "--format", "json", "nodes"];
    if extra.is_empty() {
        args.push("--all");
    }
    args.extend_from_slice(extra);
    let output = drft_bin().args(&args).output().unwrap();
    assert!(
        output.status.success(),
        "drft nodes failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("valid JSON")
}

/// The node ids in a projection, in order.
fn ids(v: &Value) -> Vec<String> {
    v["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap().to_string())
        .collect()
}

/// A node's projected metadata by id.
fn meta<'a>(v: &'a Value, id: &str) -> &'a Value {
    v["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == id)
        .unwrap_or_else(|| panic!("node {id} not in projection"))
        .get("metadata")
        .unwrap()
}

/// An exact file path projects that one node with all its namespace blocks.
#[test]
fn exact_path_projects_one_node() {
    let dir = fixture();
    let v = nodes_json(dir.path(), &["docs/a.md"]);
    assert_eq!(v["total"], 1);
    assert_eq!(ids(&v), vec!["docs/a.md"]);
    // Both the fs facts and the frontmatter block come through; _graphs does not.
    let m = meta(&v, "docs/a.md");
    assert_eq!(m["@fs"]["type"], "file");
    assert_eq!(m["@frontmatter"]["purpose"], "explains a");
    assert!(m.get("_graphs").is_none());
}

#[test]
fn exact_extensionless_path_is_not_replaced_by_markdown() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("guide"), "extensionless").unwrap();
    fs::write(dir.path().join("guide.md"), "# Markdown").unwrap();

    let v = nodes_json(dir.path(), &["guide"]);
    assert_eq!(ids(&v), vec!["guide"]);
}

#[test]
fn missing_extensionless_path_suggests_markdown_without_selecting_it() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("guide.md"), "# Markdown").unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "nodes", "guide"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("did you mean \"guide.md\"?"));
}

#[test]
fn a_subdirectory_miss_does_not_fall_through_to_the_graph_root() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("README.md"), "# Root").unwrap();
    fs::create_dir(dir.path().join("docs")).unwrap();

    let output = drft_bin()
        .current_dir(dir.path())
        .args(["nodes", "docs/README.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
}

/// A bare directory is sugar for its recursive subtree: every node under `docs/`,
/// including nested ones, and nothing above it.
#[test]
fn bare_directory_selects_subtree() {
    let dir = fixture();
    let v = nodes_json(dir.path(), &["docs/"]);
    let keys = ids(&v);
    assert!(keys.iter().any(|k| k == "docs/a.md"));
    assert!(keys.iter().any(|k| k == "docs/b.md"));
    assert!(
        keys.iter().any(|k| k == "docs/sub/c.md"),
        "subtree recurses, got: {keys:?}"
    );
    assert!(
        !keys.iter().any(|k| k == "index.md"),
        "nothing above docs/, got: {keys:?}"
    );
}

/// A glob pattern matches node keys with the same vocabulary as `.drft/config.toml` —
/// `*` stays within a path component, so `docs/*.md` excludes the nested file.
#[test]
fn glob_pattern_matches_node_keys() {
    let dir = fixture();
    let v = nodes_json(dir.path(), &["docs/*.md"]);
    let keys = ids(&v);
    assert!(keys.iter().any(|k| k == "docs/a.md"));
    assert!(keys.iter().any(|k| k == "docs/b.md"));
    assert!(
        !keys.iter().any(|k| k == "docs/sub/c.md"),
        "`*` does not cross a path separator, got: {keys:?}"
    );
}

/// With `--all`, every node in the graph is returned.
#[test]
fn all_returns_all_nodes() {
    let dir = fixture();
    let v = nodes_json(dir.path(), &[]);
    let keys = ids(&v);
    for path in ["index.md", "docs/a.md", "docs/b.md", "docs/sub/c.md"] {
        assert!(keys.iter().any(|k| k == path), "missing node {path}");
    }
}

/// `--namespace` filters the node set as well as the metadata: a node with no
/// block for the requested namespace drops out rather than appearing empty.
#[test]
fn namespace_filters_node_set_and_metadata() {
    let dir = fixture();
    let v = nodes_json(dir.path(), &["--all", "--namespace", "frontmatter"]);
    let keys = ids(&v);
    // index.md has no frontmatter block, so it drops out.
    assert!(
        !keys.iter().any(|k| k == "index.md"),
        "no frontmatter → dropped"
    );
    // The docs remain, restricted to their @frontmatter block (no @fs).
    let a = meta(&v, "docs/a.md");
    assert!(a.get("@frontmatter").is_some());
    assert!(
        a.get("@fs").is_none(),
        "metadata restricted to the namespace"
    );
}

/// The `@`-prefixed namespace form is accepted alongside the bare name.
#[test]
fn namespace_accepts_prefixed_form() {
    let dir = fixture();
    let v = nodes_json(dir.path(), &["docs/a.md", "--namespace", "@fs"]);
    let a = meta(&v, "docs/a.md");
    assert!(a.get("@fs").is_some());
    assert!(a.get("@frontmatter").is_none());
}

/// An unknown namespace is a typo, not an empty answer: it errors (exit 2) and
/// lists the declared graphs.
#[test]
fn unknown_namespace_errors_and_lists_declared() {
    let dir = fixture();
    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "nodes",
            "--all",
            "--namespace",
            "bogus",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown namespace"), "got: {stderr}");
    assert!(
        stderr.contains("fs") && stderr.contains("frontmatter") && stderr.contains("markdown"),
        "declared graphs should be listed, got: {stderr}"
    );
}

/// `--field` narrows returned metadata to named keys and drops nodes that do not
/// declare it — the projection answers which files carry the field.
#[test]
fn field_narrows_and_lists_only_declaring_nodes() {
    let dir = fixture();
    let v = nodes_json(
        dir.path(),
        &["docs/", "--namespace", "frontmatter", "--field", "purpose"],
    );
    let keys = ids(&v);
    // a.md and sub/c.md declare purpose; b.md does not and drops out.
    assert!(keys.iter().any(|k| k == "docs/a.md"));
    assert!(keys.iter().any(|k| k == "docs/sub/c.md"));
    assert!(
        !keys.iter().any(|k| k == "docs/b.md"),
        "a node without the field drops out, got: {keys:?}"
    );
    assert_eq!(
        meta(&v, "docs/a.md")["@frontmatter"]["purpose"],
        "explains a"
    );
}

/// An unmatched field is a legitimate empty result, not an error: exit 0 with no
/// nodes.
#[test]
fn unmatched_field_is_empty_not_an_error() {
    let dir = fixture();
    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "--format",
            "json",
            "nodes",
            "docs/a.md",
            "--field",
            "nonexistent",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "unmatched field is not an error");
    let v: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(v["total"], 0);
    assert!(v["nodes"].as_array().unwrap().is_empty());
}

/// A glob that matches nothing is a valid query with an empty result (exit 0),
/// distinct from a mistyped exact path.
#[test]
fn empty_glob_match_is_exit_zero() {
    let dir = fixture();
    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "--format",
            "json",
            "nodes",
            "nonesuch/**",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let v: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(v["total"], 0);
}

/// A mistyped exact path or directory errors rather than reading as an empty
/// answer.
#[test]
fn missing_exact_path_errors() {
    let dir = fixture();
    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "nodes", "docs/ghost.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("node not found"), "got: {stderr}");
}

/// Every failing selector is named in the one error, in the order given and once
/// each however it is spelled, and nothing is written to stdout. Selectors after
/// the first miss are still resolved: a later glob's zero-match hint joins the
/// error, and a later invalid glob is reported beside the misses, not instead.
#[test]
fn every_exact_miss_is_named_in_one_error() {
    let dir = fixture();
    let root = dir.path().to_str().unwrap();
    let selectors = [
        "docs/",
        "ghost.md",
        "docs/a.md",
        "zz/*.md",
        "gone/",
        "./ghost.md",
        "[bad",
    ];
    let misses = "node not found: \"ghost.md\" — no such path under the graph root; \
                  node not found: \"gone/\" — no such path under the graph root; ";
    let named = |error: &str| {
        error.starts_with(misses)
            && error[misses.len()..].contains("[bad")
            && !error[misses.len()..].contains("node not found")
    };

    for verb in ["nodes", "edges"] {
        let output = drft_bin()
            .args(["-C", root, verb])
            .args(selectors)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{verb}");
        assert!(output.stdout.is_empty(), "{verb} wrote a result");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr
                .lines()
                .any(|line| line.strip_prefix("error: ").is_some_and(named)),
            "{verb}: {stderr}"
        );

        let output = drft_bin()
            .args(["-C", root, "--format", "json", verb])
            .args(selectors)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{verb} json");
        assert!(output.stdout.is_empty(), "{verb} json wrote a result");
        let envelope: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert!(
            named(envelope["error"].as_str().unwrap()),
            "{verb} json: {envelope}"
        );
        let hints = envelope["hints"].as_array().unwrap();
        assert!(
            hints
                .iter()
                .any(|hint| hint["name"] == "zero-match-selector" && hint["locus"] == "zz/*.md"),
            "{verb} json: the glob after a miss was not resolved: {envelope}"
        );
    }
}

/// A miss adds what the filesystem settles about its path (missing, outside the
/// root, or present but not in the graph), so a caller need not list the
/// directory to tell. Where the filesystem does not settle it, the miss says what
/// it always said.
#[test]
fn a_miss_says_whether_its_path_exists() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::write(
        common::config_path(root),
        format!(
            "ignore = [\"ignored/**\", \"a/b.md\", \"listonly\"]\n{}",
            common::DEFAULT_CONFIG
        ),
    )
    .unwrap();
    for path in ["docs/a.md", "ignored/b.md", "sub/.git/g.md"] {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "# x\n").unwrap();
    }
    fs::create_dir(root.join("empty")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("docs", root.join("linkdir")).unwrap();
        std::os::unix::fs::symlink("nowhere.md", root.join("dangling.md")).unwrap();
        let made = std::process::Command::new("mkfifo")
            .arg(root.join("pipe"))
            .status()
            .unwrap();
        assert!(made.success());
        // A backslash is a separator to drft's normalization, not to the file
        // system, so a name holding one gets no claim. Ignored, so its node
        // (keyed `a/b.md` by that normalization) does not answer the read.
        fs::write(root.join("a\\b.md"), "# x\n").unwrap();
    }
    // A symlink is outside only when both its entry and its target are. One in the
    // root pointing out, spelled so `graph_key` rejects it, is not; one outside
    // pointing elsewhere outside is; one outside pointing into the root is not.
    let elsewhere = TempDir::new().unwrap();
    fs::write(elsewhere.path().join("far.md"), "# far\n").unwrap();
    fs::create_dir(elsewhere.path().join("out")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(elsewhere.path().join("far.md"), root.join("linkout.md"))
            .unwrap();
        std::os::unix::fs::symlink("out", elsewhere.path().join("extlink")).unwrap();
        std::os::unix::fs::symlink(root, elsewhere.path().join("alias")).unwrap();
    }
    // On a filesystem that ignores case, `DOCS` finds `docs`, so the spelling is
    // not settled; elsewhere it is plainly missing.
    let folds_case = root.join("DOCS").exists();

    let run = |args: &[&str]| {
        drft_bin()
            .arg("-C")
            .arg(root)
            .args(["--format", "json"])
            .args(args)
            .output()
            .unwrap()
    };
    let hint = |command: &str, glob: &str| {
        let output = run(&[command, glob]);
        assert!(output.status.success(), "{command} {glob}");
        let v: Value = serde_json::from_slice(&output.stdout).unwrap();
        v["hints"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["name"] == "zero-match-selector")
            .cloned()
            .unwrap_or_else(|| panic!("no zero-match-selector for {glob}: {v}"))
    };
    let mut globs = vec![
        (
            "notes/*.md",
            "matched no nodes; `notes/` does not exist under the graph root",
        ),
        (
            "notes/{a,b}.md",
            "matched no nodes; `notes/` does not exist under the graph root",
        ),
        (
            "../elsewhere/*.md",
            "matched no nodes; `../elsewhere/` is outside the graph root",
        ),
        (
            "notes//*.md",
            "matched no nodes; `notes/` does not exist under the graph root",
        ),
        (
            "ignored/*.md",
            "matched no nodes; `ignored/` exists, but nothing under it is in the graph",
        ),
        (
            "empty/*.md",
            "matched no nodes; `empty/` exists, but nothing under it is in the graph",
        ),
        (
            "sub/.git/*.md",
            "matched no nodes; `sub/.git/` exists, but nothing under it is in the graph",
        ),
        // The path is fine, or not settled, so the pattern is what to check:
        // below a directory with nodes, under a file, with no leading directory,
        // or spelled through `..`.
        ("docs/*.rs", "matched no nodes"),
        ("docs/a.md/*", "matched no nodes"),
        ("*.rs", "matched no nodes"),
        ("docs/../notes/*.md", "matched no nodes"),
    ];
    if folds_case {
        globs.push(("Docs/*.md", "matched no nodes"));
    } else {
        globs.push((
            "Docs/*.md",
            "matched no nodes; `Docs/` does not exist under the graph root",
        ));
    }
    if cfg!(unix) {
        globs.push((
            "linkdir/*.rs",
            "matched no nodes; `linkdir/` exists, but nothing under it is in the graph",
        ));
    }
    for (glob, message) in globs {
        for command in ["nodes", "edges"] {
            let h = hint(command, glob);
            assert_eq!(h["message"], message, "{command} {glob}");
            if message == "matched no nodes" {
                assert!(
                    h["next"].as_str().unwrap().contains("path separator"),
                    "{glob}: {h}"
                );
            } else {
                assert!(h["next"].is_null(), "{glob}: {h}");
            }
        }
    }

    let error = |args: &[&str]| {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let v: Value = serde_json::from_slice(&output.stderr).unwrap();
        v["error"].as_str().unwrap().to_string()
    };
    // Spelled from the canonical root: an absolute path through a symlinked
    // ancestor (macOS's /var) is not lexically under the root, and gets no claim.
    let absolute = fs::canonicalize(root).unwrap().join("docs/ghost.md");
    let mut paths = vec![
        (
            vec!["nodes", "notes/"],
            "— no such path under the graph root",
        ),
        (
            vec!["nodes", "docs/ghost.md"],
            "— no such path under the graph root",
        ),
        (
            vec!["nodes", absolute.to_str().unwrap()],
            "— no such path under the graph root",
        ),
        (
            vec!["nodes", "../elsewhere.md"],
            "— it resolves outside the graph root",
        ),
        (
            vec!["nodes", "ignored/b.md"],
            "— the path exists, but it is not in the graph",
        ),
        (
            vec!["nodes", "sub/.git/g.md"],
            "— the path exists, but it is not in the graph",
        ),
        (
            vec!["impact", "notes/x.md"],
            "— no such path under the graph root",
        ),
        (
            vec!["impact", "ignored/b.md"],
            "— the path exists, but it is not in the graph",
        ),
        (
            vec!["lock", "notes/x.md"],
            "— no such path under the graph root",
        ),
        (
            vec!["lock", "ignored/b.md"],
            "— the path exists, but it is not in the graph",
        ),
    ];
    if !folds_case {
        paths.push((
            vec!["nodes", "DOCS/a.md"],
            "— no such path under the graph root",
        ));
    }
    let through_link = elsewhere.path().join("extlink/ghost.md");
    if cfg!(unix) {
        paths.push((
            vec!["nodes", "pipe"],
            "— the path exists, but it is not in the graph",
        ));
        paths.push((
            vec!["nodes", through_link.to_str().unwrap()],
            "— it resolves outside the graph root",
        ));
    }
    for (args, says) in paths {
        let message = error(&args);
        assert!(message.ends_with(says), "{args:?}: {message}");
    }
    // Where the filesystem does not settle it, the miss says what it always said:
    // the root itself; paths spelled through `..`; a file used as a directory; a
    // different case where the filesystem ignores case; and, off Windows, a
    // symlink that leads nowhere and a name holding a backslash.
    let name = root.file_name().unwrap().to_str().unwrap();
    let mut unsettled = vec![
        ".".to_string(),
        "docs/..".to_string(),
        format!("../{name}/docs/a.md"),
        "docs/../notes/x.md".to_string(),
        "docs/a.md/x".to_string(),
        // A trailing slash on a file names no directory.
        "ignored/b.md/".to_string(),
    ];
    if folds_case {
        unsettled.push("DOCS/a.md".to_string());
    }
    if cfg!(unix) {
        unsettled.push("dangling.md/x".to_string());
        unsettled.push("linkdir/../docs/ghost.md".to_string());
        unsettled.push("a\\b.md".to_string());
        unsettled.push(format!("../{name}/linkout.md"));
        unsettled.push("pipe/".to_string());
        // Through the alias, the root's own link is inside; and `..` past a
        // missing directory climbs from nowhere the filesystem can place.
        for through in [
            "alias/ghost.md",
            "alias/linkout.md/x",
            "extlink/missing/../../alias/docs/a.md",
        ] {
            let path = elsewhere.path().join(through);
            unsettled.push(path.to_str().unwrap().to_string());
        }
    }
    for path in unsettled {
        let message = error(&["nodes", &path]);
        assert_eq!(message, format!("node not found: \"{path}\""));
    }

    // A directory that can be listed but not searched: the name is absent from the
    // listing, yet the filesystem cannot say what the spelling finds, so no claim.
    // Root searches it anyway, which is when there is nothing to check.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let listonly = root.join("listonly");
        fs::create_dir(&listonly).unwrap();
        fs::write(listonly.join("r.md"), "# r\n").unwrap();
        fs::set_permissions(&listonly, fs::Permissions::from_mode(0o444)).unwrap();
        let denied = fs::symlink_metadata(listonly.join("R.md"))
            .is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied);
        if denied {
            let message = error(&["nodes", "listonly/R.md"]);
            assert_eq!(message, "node not found: \"listonly/R.md\"");
        }
        fs::set_permissions(&listonly, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Text output is a node id followed by its indented namespace/field metadata,
/// one node per block — legible without parsing JSON.
#[test]
fn text_format_is_node_then_indented_metadata() {
    let dir = fixture();
    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "nodes",
            "docs/a.md",
            "--namespace",
            "frontmatter",
            "--field",
            "purpose",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout,
        "docs/a.md\n  @frontmatter\n    purpose: explains a\n"
    );
}

/// Text output defaults without `--format` and separates node blocks with a blank
/// line.
#[test]
fn text_format_is_the_default_and_separates_nodes() {
    let dir = fixture();
    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "nodes",
            "docs/",
            "--namespace",
            "frontmatter",
            "--field",
            "status",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    // a.md (status: draft) then a blank line then b.md.
    assert!(stdout.contains("docs/a.md\n"), "got: {stdout}");
    assert!(
        stdout.contains("status: draft\n\ndocs/b.md"),
        "blank line between node blocks, got: {stdout}"
    );
}

/// When a `docs.md` file and a `docs/` directory both exist, every spelling of the
/// directory selector still names exactly the subtree — the sibling file must not
/// leak in, so `docs`, `docs/`, and `docs/**` stay one set.
#[test]
fn directory_selector_is_not_shadowed_by_a_sibling_md_file() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("docs.md"), "# Docs, the file").unwrap();
    let docs = dir.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    fs::write(docs.join("a.md"), "# A").unwrap();

    for sel in ["docs", "docs/", "docs/**"] {
        let v = nodes_json(dir.path(), &[sel]);
        let keys = ids(&v);
        assert!(
            keys.iter().any(|k| k == "docs/a.md"),
            "{sel}: names the subtree, got {keys:?}"
        );
        assert!(
            !keys.iter().any(|k| k == "docs.md"),
            "{sel}: the sibling file must not leak in, got {keys:?}"
        );
    }
}

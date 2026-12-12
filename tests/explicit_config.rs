//! `--config <path|->`: a configuration the caller names, read at call time.
//! The start directory is the graph root, nothing is discovered above it or
//! read from `.drft/`, and the run keeps no baseline.

mod common;

use common::drft_bin;
use serde_json::Value;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const SPEC: &str = "[graphs.markdown]\nparser = \"markdown\"\nfiles = [\"**/*.md\"]\n";

fn run_in(dir: &Path, args: &[&str]) -> Output {
    drft_bin().current_dir(dir).args(args).output().unwrap()
}

fn run_with_stdin(dir: &Path, args: &[&str], stdin: &str) -> Output {
    let mut child = drft_bin()
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

/// Run a command whose stdin stays open and never delivers anything, failing
/// the test if it does not finish in time. A run that reads stdin, or opens a
/// named pipe standing in for project state, blocks here instead of passing.
fn run_bounded(command: &mut Command) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _held_open = child.stdin.take();
    let deadline = Instant::now() + Duration::from_secs(20);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            child.kill().unwrap();
            panic!("{command:?} blocked: it read stdin or a pipe it should never open");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().unwrap()
}

fn json(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes)
        .unwrap_or_else(|e| panic!("not JSON ({e}): {}", String::from_utf8_lossy(bytes)))
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn node_ids(output: &Output) -> Vec<String> {
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(output));
    let mut ids: Vec<String> = json(&output.stdout)["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["id"].as_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids
}

fn names(diagnostics: &Value) -> Vec<String> {
    diagnostics
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["name"].as_str().unwrap().to_owned())
        .collect()
}

fn hint_loci(document: &Value, name: &str) -> Vec<String> {
    document["hints"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|hint| hint["name"] == name)
        .map(|hint| hint["locus"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// A refusal travels as an error: nothing on stdout, and the JSON envelope on
/// stderr with exit code 2.
fn assert_refused_in_json(output: &Output) -> Value {
    assert_eq!(output.status.code(), Some(2), "stderr: {}", stderr(output));
    assert!(output.stdout.is_empty(), "stdout: {:?}", output.stdout);
    let envelope = json(&output.stderr);
    assert_eq!(envelope["exit_code"], 2);
    envelope
}

#[cfg(unix)]
fn mkfifo(path: &Path) {
    let status = Command::new("mkfifo").arg(path).status().unwrap();
    assert!(status.success(), "mkfifo {}", path.display());
}

#[cfg(unix)]
#[test]
fn a_named_configuration_never_opens_project_state_or_walks_up() {
    // Every state file a project-mode run would read is a named pipe, so opening
    // any of them blocks. Discovery only stats paths, so the pipes do not catch
    // it; `a_named_configuration_roots_at_the_start_directory_inside_a_project`
    // does.
    let temp = TempDir::new().unwrap();
    let parent = temp.path().join("parent");
    let root = parent.join("proj");
    fs::create_dir_all(root.join(".drft")).unwrap();
    fs::create_dir_all(parent.join(".drft")).unwrap();
    mkfifo(&parent.join(".drft/config.toml"));
    mkfifo(&root.join(".drft/config.toml"));
    mkfifo(&root.join(".drft/lock.toml"));
    // Legacy root files are refused before any project read; here they are
    // ordinary files under the root.
    fs::write(root.join("drft.toml"), "").unwrap();
    fs::write(root.join("a.md"), "[b](b.md)\n").unwrap();
    fs::write(root.join("b.md"), "# B\n").unwrap();
    let spec = temp.path().join("spec.toml");
    fs::write(&spec, SPEC).unwrap();

    for args in [
        &["nodes", "--all"][..],
        &["edges", "--all"],
        &["graph"],
        &["check"],
        &["impact", "b.md"],
        &["config", "--show-ignores"],
    ] {
        let output = run_bounded(
            drft_bin()
                .current_dir(&root)
                .arg("--config")
                .arg(&spec)
                .args(["--format", "json"])
                .args(args),
        );
        assert!(
            matches!(output.status.code(), Some(0 | 1)),
            "{args:?}: {}",
            stderr(&output)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            !stdout.contains(".drft"),
            "{args:?} reported state: {stdout}"
        );
    }

    let nodes = run_in(
        &root,
        &[
            "--config",
            spec.to_str().unwrap(),
            "nodes",
            "--all",
            "--format",
            "json",
        ],
    );
    assert_eq!(node_ids(&nodes), ["a.md", "b.md", "drft.toml"]);
}

#[test]
fn a_named_configuration_roots_at_the_start_directory_inside_a_project() {
    // Discovery from `proj/sub` would root at `proj`, whose configuration
    // declares a different graph, and would resolve the relative spec path
    // against `proj`, where no spec exists.
    let temp = TempDir::new().unwrap();
    let proj = temp.path().join("proj");
    let sub = proj.join("sub");
    fs::create_dir_all(&sub).unwrap();
    fs::write(
        common::config_path(&proj),
        "[graphs.project]\nparser = \"markdown\"\n",
    )
    .unwrap();
    fs::write(proj.join("top.md"), "# Top\n").unwrap();
    fs::write(sub.join("x.md"), "# X\n").unwrap();
    fs::write(sub.join("spec.toml"), SPEC).unwrap();

    let output = run_in(
        &sub,
        &[
            "--config",
            "spec.toml",
            "nodes",
            "--all",
            "--format",
            "json",
        ],
    );
    assert_eq!(node_ids(&output), ["spec.toml", "x.md"]);
    let document = json(&output.stdout);
    let x = document["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == "x.md")
        .unwrap();
    assert!(x["metadata"].get("@markdown").is_some(), "{x}");
}

#[test]
fn config_show_ignores_with_a_named_configuration_reports_for_the_start_directory() {
    let repo = TempDir::new().unwrap();
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(repo.path())
        .status()
        .unwrap();
    assert!(status.success());
    let proj = repo.path().join("proj");
    let sub = proj.join("sub");
    fs::create_dir_all(proj.join("other")).unwrap();
    fs::create_dir_all(&sub).unwrap();
    fs::write(common::config_path(&proj), SPEC).unwrap();
    fs::write(repo.path().join(".gitignore"), "*.tmp\n").unwrap();
    fs::write(proj.join("other/.gitignore"), "x\n").unwrap();
    fs::write(sub.join(".gitignore"), "y\n").unwrap();
    fs::write(repo.path().join("spec.toml"), SPEC).unwrap();

    let output = run_in(
        &sub,
        &[
            "--config",
            "../../spec.toml",
            "config",
            "--show-ignores",
            "--format",
            "json",
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    // Discovery would report for `proj`, including `other/.gitignore`.
    assert_eq!(
        json(&output.stdout)["gitignore"]["files"],
        serde_json::json!(["../../.gitignore", ".gitignore"])
    );
}

#[cfg(unix)]
#[test]
fn a_symlinked_or_non_directory_drft_does_not_stop_a_named_configuration() {
    let temp = TempDir::new().unwrap();
    let outside = temp.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("lock.toml"), "not a lockfile {{{").unwrap();
    let spec = temp.path().join("spec.toml");
    fs::write(&spec, SPEC).unwrap();

    let linked = temp.path().join("linked");
    fs::create_dir_all(&linked).unwrap();
    std::os::unix::fs::symlink(&outside, linked.join(".drft")).unwrap();
    let file = temp.path().join("file");
    fs::create_dir_all(&file).unwrap();
    fs::write(file.join(".drft"), "").unwrap();

    for root in [&linked, &file] {
        fs::write(root.join("a.md"), "# A\n").unwrap();
        let output = run_in(
            root,
            &[
                "--config",
                spec.to_str().unwrap(),
                "check",
                "--format",
                "json",
            ],
        );
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        let document = json(&output.stdout);
        assert_eq!(names(&document["diagnostics"]), ["detached-node"]);
        assert_eq!(document["hints"], serde_json::json!([]));
    }
}

#[test]
fn check_with_a_named_configuration_evaluates_structure_not_history() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    fs::write(common::config_path(root), SPEC).unwrap();
    fs::write(root.join("a.md"), "[b](b.md) [gone](gone.md)\n").unwrap();
    fs::write(root.join("b.md"), "# B\n").unwrap();
    fs::write(root.join("skip.md"), "[gone](gone.md)\n").unwrap();
    // A real baseline that is stale by the time the explicit run reads the tree.
    let locked = run_in(root, &["lock", "--all"]);
    assert_eq!(locked.status.code(), Some(0), "{}", stderr(&locked));
    fs::write(root.join("b.md"), "# B, edited\n").unwrap();
    fs::write(root.join("new.md"), "[b](b.md)\n").unwrap();

    let project = run_in(root, &["check", "--format", "json"]);
    let project_names = names(&json(&project.stdout)["diagnostics"]);
    assert!(
        project_names.iter().any(|name| name == "stale-node"),
        "the fixture must be stale in project mode: {project_names:?}"
    );

    let spec = root.join("spec.toml");
    fs::write(
        &spec,
        format!("{SPEC}\n[rules]\nunresolved-edge = {{ severity = \"error\", ignore = [\"skip.md\"] }}\n"),
    )
    .unwrap();
    let output = run_in(
        root,
        &["--config", "spec.toml", "check", "--format", "json"],
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let document = json(&output.stdout);
    let diagnostics = document["diagnostics"].as_array().unwrap();
    let unresolved: Vec<&str> = diagnostics
        .iter()
        .filter(|d| d["name"] == "unresolved-edge")
        .map(|d| d["subject"].as_str().unwrap())
        .collect();
    assert_eq!(unresolved, ["a.md"]);
    for diagnostic in diagnostics {
        let name = diagnostic["name"].as_str().unwrap();
        assert!(
            !drft::rules::staleness::RULES.contains(&name) && name != "no-baseline",
            "history finding in a run that keeps no baseline: {diagnostic}"
        );
        assert!(!diagnostic["subject"].as_str().unwrap().starts_with(".drft"));
    }
    assert_eq!(document["hints"], serde_json::json!([]));
}

#[test]
fn a_named_configuration_that_requires_a_baseline_fails_closed() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    fs::write(root.join("a.md"), "# A\n").unwrap();

    for rule in [
        "no-baseline = \"error\"",
        "no-baseline = { severity = \"error\" }",
    ] {
        // The usage section's hint is raised while loading, before the refusal,
        // and must reach the error envelope.
        fs::write(
            root.join("spec.toml"),
            format!("{SPEC}\n[rules]\n{rule}\n\n[experimental.usage]\n"),
        )
        .unwrap();
        for args in [
            &["check"][..],
            &["impact", "a.md"],
            &["nodes", "--all"],
            &["config", "--show-ignores"],
        ] {
            let output = run_in(
                root,
                &[&["--config", "spec.toml", "--format", "json"][..], args].concat(),
            );
            let envelope = assert_refused_in_json(&output);
            assert!(
                envelope["error"]
                    .as_str()
                    .unwrap()
                    .contains("no-baseline = \"error\""),
                "{rule} {args:?}: {envelope}"
            );
            // `config --show-ignores` discards load-time hints in both modes:
            // a report about ignore sources has nowhere to put them.
            if args != ["config", "--show-ignores"] {
                assert_eq!(
                    hint_loci(&envelope, "inert-usage-section"),
                    ["experimental.usage"],
                    "{rule} {args:?}"
                );
            }
        }
    }

    for rule in [
        "no-baseline = \"warn\"",
        "no-baseline = \"off\"",
        "no-baseline = { ignore = [\"x.md\"] }",
    ] {
        fs::write(root.join("spec.toml"), format!("{SPEC}\n[rules]\n{rule}\n")).unwrap();
        let output = run_in(root, &["--config", "spec.toml", "check"]);
        assert_eq!(output.status.code(), Some(0), "{rule}: {}", stderr(&output));
    }
}

#[test]
fn history_rules_promoted_in_a_named_configuration_say_they_configure_nothing() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    fs::write(root.join("a.md"), "# A\n").unwrap();
    fs::write(
        root.join("spec.toml"),
        format!(
            "{SPEC}\n[rules]\ndetached-node = \"off\"\nstale-node = \"error\"\nnew-edge = {{ severity = \"error\" }}\nstale-edge = \"warn\"\n"
        ),
    )
    .unwrap();

    let output = run_in(
        root,
        &["--config", "spec.toml", "check", "--format", "json"],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let document = json(&output.stdout);
    assert_eq!(document["diagnostics"], serde_json::json!([]));
    let mut loci = hint_loci(&document, "inert-history-rule");
    loci.sort();
    assert_eq!(loci, ["rules.new-edge", "rules.stale-node"]);

    // The same file as a project configuration gates as written, with no hint.
    fs::write(
        common::config_path(root),
        fs::read_to_string(root.join("spec.toml")).unwrap(),
    )
    .unwrap();
    let project = run_in(root, &["check", "--format", "json"]);
    assert!(hint_loci(&json(&project.stdout), "inert-history-rule").is_empty());
}

#[test]
fn a_relative_configuration_path_resolves_against_the_start_directory() {
    let temp = TempDir::new().unwrap();
    let a = temp.path();
    let notes = a.join("notes");
    fs::create_dir_all(&notes).unwrap();
    fs::write(
        a.join("spec.toml"),
        "[graphs.outer]\nparser = \"markdown\"\n",
    )
    .unwrap();
    fs::write(
        notes.join("spec.toml"),
        "[graphs.inner]\nparser = \"markdown\"\n",
    )
    .unwrap();
    fs::write(notes.join("x.md"), "# X\n").unwrap();

    let graphs = |dir: &Path, args: &[&str]| -> (Vec<String>, Vec<String>) {
        let output = run_in(
            dir,
            &[args, &["nodes", "--all", "--format", "json"]].concat(),
        );
        let ids = node_ids(&output);
        let document = json(&output.stdout);
        let x = document["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["id"].as_str().unwrap().ends_with("x.md"))
            .unwrap();
        let mut namespaces: Vec<String> = x["metadata"]
            .as_object()
            .unwrap()
            .keys()
            .filter(|key| *key != "@fs")
            .cloned()
            .collect();
        namespaces.sort();
        (
            ids.into_iter().filter(|id| id.ends_with(".md")).collect(),
            namespaces,
        )
    };

    let expect = |ids: &[&str], namespace: &str| {
        (
            ids.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
            vec![namespace.to_owned()],
        )
    };
    assert_eq!(
        graphs(a, &["-C", "notes", "--config", "spec.toml"]),
        expect(&["x.md"], "@inner")
    );
    assert_eq!(
        graphs(a, &["--config", "spec.toml", "-C", "notes"]),
        expect(&["x.md"], "@inner")
    );
    assert_eq!(
        graphs(a, &["--config", "notes/spec.toml"]),
        expect(&["notes/x.md"], "@inner")
    );
    assert_eq!(
        graphs(&notes, &["--config", "../spec.toml"]),
        expect(&["x.md"], "@outer")
    );
}

#[test]
fn configuration_errors_name_the_source_they_read() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    fs::write(root.join("a.md"), "# A\n").unwrap();
    for (case, spec) in [
        ("syntax", "[graphs.markdown\n"),
        ("unknown top-level key", "include = []\n"),
        (
            "unknown graph key",
            "[graphs.m]\nparser = \"markdown\"\nfilez = []\n",
        ),
        (
            "unknown rule-table key",
            "[rules.detached-node]\nseverity = \"off\"\nwhy = 1\n",
        ),
        ("graph name", "[graphs._x]\nparser = \"markdown\"\n"),
        (
            "reserved graph name",
            "[graphs.fs]\nparser = \"markdown\"\n",
        ),
        ("unknown parser", "[graphs.m]\nparser = \"yaml\"\n"),
        (
            "edge_keys on markdown",
            "[graphs.m]\nparser = \"markdown\"\nedge_keys = [\"x\"]\n",
        ),
        (
            "bad ignore glob",
            "[rules.detached-node]\nignore = [\"a[\"]\n",
        ),
        ("usage type", "[experimental.usage]\nenabled = \"yes\"\n"),
    ] {
        fs::write(common::config_path(root), spec).unwrap();
        let project = run_in(root, &["check"]);
        assert_eq!(
            project.status.code(),
            Some(2),
            "{case}: project mode accepted it"
        );

        fs::write(root.join("spec.toml"), spec).unwrap();
        let named = run_in(root, &["--config", "spec.toml", "check"]);
        let piped = run_with_stdin(root, &["--config", "-", "check"], spec);
        for (output, source) in [(&named, "spec.toml"), (&piped, "<stdin>")] {
            assert_eq!(output.status.code(), Some(2), "{case} via {source}");
            let message = stderr(output);
            assert!(
                !message.contains(".drft/config.toml"),
                "{case} via {source} names a file it never read: {message}"
            );
            if !matches!(
                case,
                "reserved graph name"
                    | "unknown parser"
                    | "edge_keys on markdown"
                    | "bad ignore glob"
            ) {
                assert!(message.contains(source), "{case} via {source}: {message}");
            }
        }
    }
}

#[test]
fn stdin_supplies_a_configuration_and_refuses_to_run_on_nothing() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    fs::write(root.join("a.md"), "[b](b.md)\n").unwrap();
    fs::write(root.join("b.md"), "# B\n").unwrap();

    let output = run_with_stdin(
        root,
        &["--config=-", "edges", "--all", "--format", "json"],
        SPEC,
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(json(&output.stdout)["edges"].as_array().unwrap().len(), 1);

    for nothing in ["", "\n", " \t\r\n", "\u{feff}", "\u{feff}\n  \n"] {
        let output = run_with_stdin(
            root,
            &["--config", "-", "--format", "json", "check"],
            nothing,
        );
        let envelope = assert_refused_in_json(&output);
        assert!(
            envelope["error"]
                .as_str()
                .unwrap()
                .contains("read nothing but whitespace from stdin"),
            "{nothing:?}: {envelope}"
        );
    }

    // An empty file is still a valid configuration: an fs-only graph.
    fs::write(root.join("empty.toml"), "").unwrap();
    let nodes = run_in(
        root,
        &[
            "--config",
            "empty.toml",
            "nodes",
            "--all",
            "--format",
            "json",
        ],
    );
    assert_eq!(node_ids(&nodes), ["a.md", "b.md", "empty.toml"]);
}

#[test]
fn a_named_configuration_never_enables_usage_collection() {
    let temp = TempDir::new().unwrap();
    let home = temp.path().join("home");
    let xdg = temp.path().join("xdg");
    let parent = temp.path().join("parent");
    let root = parent.join("proj");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&xdg).unwrap();
    fs::create_dir_all(&root).unwrap();
    // An enclosing project that does opt in must not be consulted.
    fs::write(
        common::config_path(&parent),
        format!("{SPEC}\n[experimental.usage]\nenabled = true\n"),
    )
    .unwrap();
    fs::write(root.join("a.md"), "# A\n").unwrap();

    let run = |spec: &str| -> Output {
        fs::write(root.join("spec.toml"), spec).unwrap();
        drft_bin()
            .current_dir(&root)
            .env("HOME", &home)
            .env("XDG_CACHE_HOME", &xdg)
            .args(["--config", "spec.toml", "--format", "json", "graph"])
            .output()
            .unwrap()
    };

    for (section, hinted) in [
        ("\n[experimental.usage]\nenabled = true\n", true),
        ("\n[experimental.usage]\nenabled = false\n", true),
        ("\n[experimental.usage]\n", true),
        ("\n[experimental]\n", false),
        ("", false),
    ] {
        let output = run(&format!("{SPEC}{section}"));
        assert_eq!(
            output.status.code(),
            Some(0),
            "{section:?}: {}",
            stderr(&output)
        );
        // Bare JGF on stdout, so hints travel in the stderr envelope.
        let loci = if output.stderr.is_empty() {
            Vec::new()
        } else {
            hint_loci(&json(&output.stderr), "inert-usage-section")
        };
        let expected: &[&str] = if hinted { &["experimental.usage"] } else { &[] };
        assert_eq!(loci, expected, "{section:?}");
    }
    assert!(
        fs::read_dir(&home).unwrap().next().is_none()
            && fs::read_dir(&xdg).unwrap().next().is_none(),
        "a run with --config wrote a usage cache"
    );
}

#[test]
fn lock_and_init_refuse_a_named_configuration_before_reading_anything() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    fs::write(root.join("a.md"), "# A\n").unwrap();

    for args in [&["lock", "--all"][..], &["lock", "a.md"], &["init"]] {
        // stdin stays open: a refusal that read the spec first would block.
        let output = run_bounded(
            drft_bin()
                .current_dir(root)
                .args(["--config", "-", "--format", "json"])
                .args(args),
        );
        let envelope = assert_refused_in_json(&output);
        assert!(
            envelope["error"].as_str().unwrap().contains("--config"),
            "{args:?}: {envelope}"
        );
        assert_eq!(envelope["hints"], serde_json::json!([]), "{args:?}");
        assert!(
            !root.join(".drft").exists(),
            "{args:?} created project state"
        );
    }
}

#[test]
fn a_named_configuration_needs_a_directory_root_outside_drft_state() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    fs::create_dir_all(root.join("proj/.drft/sub")).unwrap();
    fs::write(root.join("proj/.drft/config.toml"), SPEC).unwrap();
    fs::write(root.join("a.md"), "# A\n").unwrap();
    fs::write(root.join("spec.toml"), SPEC).unwrap();
    let spec = root.join("spec.toml");

    for start in ["a.md", "proj/.drft", "proj/.drft/sub"] {
        let output = run_in(
            root,
            &[
                "-C",
                start,
                "--config",
                spec.to_str().unwrap(),
                "--format",
                "json",
                "nodes",
                "--all",
            ],
        );
        assert_refused_in_json(&output);
    }
}

#[test]
fn a_named_configuration_keeps_repository_ignores() {
    let repo = TempDir::new().unwrap();
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(repo.path())
        .status()
        .unwrap();
    assert!(status.success());
    fs::write(repo.path().join(".gitignore"), "*.tmp\n").unwrap();
    let sub = repo.path().join("sub");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("a.md"), "# A\n").unwrap();
    fs::write(sub.join("x.tmp"), "scratch\n").unwrap();
    fs::write(repo.path().join("spec.toml"), SPEC).unwrap();

    let output = run_in(
        repo.path(),
        &[
            "-C",
            "sub",
            "--config",
            "../spec.toml",
            "nodes",
            "--all",
            "--format",
            "json",
        ],
    );
    assert_eq!(node_ids(&output), ["a.md"]);
}

#[test]
fn guide_never_reads_a_named_configuration() {
    let temp = TempDir::new().unwrap();
    for spec in ["-", "/nonexistent/spec.toml"] {
        let output = run_bounded(
            drft_bin()
                .current_dir(temp.path())
                .args(["--config", spec, "guide", "--format", "json"]),
        );
        assert_eq!(output.status.code(), Some(0), "{spec}: {}", stderr(&output));
    }
}

#[test]
fn impact_with_a_named_configuration_reports_structure_without_history() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    fs::write(common::config_path(root), SPEC).unwrap();
    fs::write(root.join("a.md"), "[b](b.md)\n").unwrap();
    fs::write(root.join("b.md"), "[gone](gone.md)\n").unwrap();
    fs::write(root.join("c.md"), "[b](b.md)\n").unwrap();
    let locked = run_in(root, &["lock", "--all"]);
    assert_eq!(locked.status.code(), Some(0), "{}", stderr(&locked));
    // a.md no longer links b.md: a removed edge against the baseline.
    fs::write(root.join("a.md"), "# A\n").unwrap();

    let impact = ["impact", "b.md", "--direction", "both", "--format", "json"];
    let project = run_in(root, &impact);
    assert!(
        names(&json(&project.stdout)["diagnostics"]).contains(&"removed-edge".to_owned()),
        "the fixture must show a removed edge in project mode"
    );

    fs::write(common::lock_path(root), "not a lockfile {{{").unwrap();
    fs::write(root.join("spec.toml"), SPEC).unwrap();
    let output = run_in(root, &[&["--config", "spec.toml"][..], &impact].concat());
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let document = json(&output.stdout);
    assert_eq!(names(&document["diagnostics"]), ["unresolved-edge"]);
    assert_eq!(document["hints"], serde_json::json!([]));
}

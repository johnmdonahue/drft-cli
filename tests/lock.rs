mod common;
use common::drft_bin;
use std::fs;
use tempfile::TempDir;

fn check(dir: &std::path::Path) -> String {
    let output = drft_bin()
        .args(["-C", dir.to_str().unwrap(), "check"])
        .output()
        .unwrap();
    assert!(output.status.success(), "check should exit 0 on warnings");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn lock_all(dir: &std::path::Path) {
    let output = drft_bin()
        .args(["-C", dir.to_str().unwrap(), "lock", "--all"])
        .output()
        .unwrap();
    assert!(output.status.success(), "lock should exit 0");
}

/// First lock writes `.drft/lock.toml` in the path-keyed format (node hashes + nested
/// edge target hashes), with no version field. A subsequent check is clean.
#[test]
fn first_lock_then_clean_check() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "[setup](setup.md)").unwrap();
    fs::write(dir.path().join("setup.md"), "# Setup").unwrap();

    lock_all(dir.path());

    let lockfile = fs::read_to_string(common::lock_path(dir.path())).unwrap();
    assert!(lockfile.contains("[[node]]"));
    assert!(lockfile.contains("path = \"index.md\""));
    assert!(lockfile.contains("[[node.edge]]"));
    assert!(lockfile.contains("target = \"setup.md\""));
    assert!(lockfile.contains("b3:"));
    assert!(
        !lockfile.contains("version"),
        "lockfile should carry no version field"
    );
    // `.drft/lock.toml` is drft's own artifact, never a graph node.
    assert!(
        !lockfile.contains("path = \".drft/lock.toml\""),
        "the lockfile should not list itself as a node"
    );

    let stdout = check(dir.path());
    assert!(
        !stdout.contains("stale"),
        "expected no staleness after lock, got: {stdout}"
    );
}

/// Editing a dependency after lock reports stale-node on the edited file and
/// stale-edge on its dependent.
#[test]
fn edit_dependency_reports_stale_node_and_stale_edge() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "[setup](setup.md)").unwrap();
    fs::write(dir.path().join("setup.md"), "# Setup").unwrap();

    lock_all(dir.path());
    fs::write(dir.path().join("setup.md"), "# Setup (edited)").unwrap();

    let stdout = check(dir.path());
    assert!(
        stdout.contains("warn[stale-node]: setup.md"),
        "expected stale-node on the edited file, got: {stdout}"
    );
    assert!(
        stdout.contains("warn[stale-edge]: index.md"),
        "expected stale-edge on the dependent, got: {stdout}"
    );
}

/// Re-locking after an edit clears the staleness.
#[test]
fn relock_clears_staleness() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "[setup](setup.md)").unwrap();
    fs::write(dir.path().join("setup.md"), "# Setup").unwrap();

    lock_all(dir.path());
    fs::write(dir.path().join("setup.md"), "# Setup (edited)").unwrap();
    assert!(check(dir.path()).contains("stale"));

    lock_all(dir.path());
    assert!(
        !check(dir.path()).contains("stale"),
        "re-locking should clear staleness"
    );
}

/// Deleting a linked file after lock reports unresolved-edge on the linker and
/// removed-node for the deleted file.
#[test]
fn deleted_file_reports_unresolved_and_removed_node() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "[setup](setup.md)").unwrap();
    fs::write(dir.path().join("setup.md"), "# Setup").unwrap();

    lock_all(dir.path());
    fs::remove_file(dir.path().join("setup.md")).unwrap();

    let stdout = check(dir.path());
    assert!(
        stdout.contains("unresolved-edge"),
        "expected unresolved-edge, got: {stdout}"
    );
    assert!(
        stdout.contains("removed-node"),
        "expected removed-node, got: {stdout}"
    );
}

/// Several paths lock in one invocation, leaving everything else stale. The
/// scoped form exists so the assertion "this was reviewed" stays narrow enough
/// to be true, and one-path-per-invocation pushed callers toward the bulk form.
#[test]
fn scoped_lock_accepts_several_paths() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    for name in ["a", "b", "c"] {
        fs::write(dir.path().join(format!("{name}.md")), format!("# {name}")).unwrap();
    }
    lock_all(dir.path());

    for name in ["a", "b", "c"] {
        fs::write(
            dir.path().join(format!("{name}.md")),
            format!("# {name} edited"),
        )
        .unwrap();
    }

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "a.md", "b.md"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let stdout = check(dir.path());
    assert!(!stdout.contains("stale-node]: a.md"), "got: {stdout}");
    assert!(!stdout.contains("stale-node]: b.md"), "got: {stdout}");
    assert!(
        stdout.contains("stale-node]: c.md"),
        "c.md was not named and must stay stale, got: {stdout}"
    );
}

/// Every path resolves before any is written. A partial lock would claim some
/// files were reviewed and drop the rest without saying so.
#[test]
fn scoped_lock_writes_nothing_when_a_path_is_unresolvable() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("a.md"), "# a").unwrap();
    lock_all(dir.path());
    fs::write(dir.path().join("a.md"), "# a edited").unwrap();

    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "lock",
            "a.md",
            "typo.md",
            "other.md",
            "./typo.md",
        ])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2), "unresolvable path exits 2");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.lines().any(|line| line
            == "error: node not found: \"typo.md\" — no such path under the graph root; \
                node not found: \"other.md\" — no such path under the graph root"),
        "every unresolvable path is named once, in order, got: {stderr}"
    );
    let stdout = check(dir.path());
    assert!(
        stdout.contains("stale-node]: a.md"),
        "a.md must not be locked when a later path fails, got: {stdout}"
    );
}

/// Locking a path whose file has been deleted drops its lock entry, clearing
/// `removed-node`. The deletion is the finding, so naming the vanished path is how
/// you review it — the case the graph alone cannot resolve, since the node is gone.
#[test]
fn scoped_lock_drops_a_removed_node() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "[doomed](doomed.md)").unwrap();
    fs::write(dir.path().join("doomed.md"), "# Doomed").unwrap();
    lock_all(dir.path());

    fs::remove_file(dir.path().join("doomed.md")).unwrap();
    assert!(check(dir.path()).contains("removed-node"));

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "doomed.md"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "locking a removed path should succeed, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !check(dir.path()).contains("removed-node"),
        "removed-node should be cleared after locking the deleted path"
    );
}

#[test]
fn a_bare_path_does_not_drop_a_removed_markdown_entry() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("guide.md"), "# Guide").unwrap();
    lock_all(dir.path());
    fs::remove_file(dir.path().join("guide.md")).unwrap();
    let before = fs::read_to_string(common::lock_path(dir.path())).unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "guide"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("did you mean \"guide.md\"?"));
    assert_eq!(
        fs::read_to_string(common::lock_path(dir.path())).unwrap(),
        before
    );
}

/// A batch of a repaired live path and a deleted one locks in one atomic call: the
/// live path re-snapshots, the deleted one drops. This is the workflow the earlier
/// one-path-per-call form could not express without the forbidden bare `drft lock`.
#[test]
fn scoped_lock_batches_a_live_update_with_a_drop() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(
        dir.path().join("index.md"),
        "[guide](guide.md) [doomed](doomed.md)",
    )
    .unwrap();
    fs::write(dir.path().join("guide.md"), "# Guide").unwrap();
    fs::write(dir.path().join("doomed.md"), "# Doomed").unwrap();
    lock_all(dir.path());

    // Delete one target and repair the citing document in the same breath.
    fs::remove_file(dir.path().join("doomed.md")).unwrap();
    fs::write(dir.path().join("index.md"), "[guide](guide.md)").unwrap();

    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "lock",
            "index.md",
            "doomed.md",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());

    let stdout = check(dir.path());
    for finding in ["removed-node", "removed-edge", "stale"] {
        assert!(
            !stdout.contains(finding),
            "expected no {finding} after the batch lock, got: {stdout}"
        );
    }
}

/// Locking a directory fails. A directory is a graph node, but it carries no hash
/// or outbound edges and therefore has no lock entry. Exit 0 would assert that the
/// requested lock succeeded even though the command changed nothing.
#[test]
fn scoped_lock_of_a_directory_errors_and_writes_nothing() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::create_dir(dir.path().join("sub")).unwrap();
    fs::write(dir.path().join("sub").join("a.md"), "# A").unwrap();
    fs::write(dir.path().join("index.md"), "[sub](sub)").unwrap();
    lock_all(dir.path());
    let before = fs::read_to_string(common::lock_path(dir.path())).unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "sub"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.is_empty(), "stdout={stdout:?}");
    assert!(
        stderr.contains("cannot lock directory node \"sub\""),
        "stderr={stderr:?}"
    );
    assert_eq!(
        fs::read_to_string(common::lock_path(dir.path())).unwrap(),
        before,
        "a directory lock must not rewrite the baseline"
    );
}

/// Every exact-path spelling of a directory fails rather than being reinterpreted
/// as a recursive selector.
#[test]
fn every_directory_spelling_errors() {
    for spelling in ["sub", "sub/", "./sub"] {
        let dir = TempDir::new().unwrap();
        fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("sub").join("a.md"), "# A").unwrap();
        fs::write(dir.path().join("index.md"), "[sub](sub)").unwrap();
        lock_all(dir.path());

        let output = drft_bin()
            .args(["-C", dir.path().to_str().unwrap(), "lock", spelling])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{spelling:?} should exit 2");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("cannot lock directory node"),
            "{spelling:?} did not explain the refusal: stderr={stderr:?}"
        );
    }
}

/// A directory lock in a repo that has never been locked writes no lockfile.
///
/// It used to write one containing `node = []` — a valid, parseable, zero-entry
/// baseline produced by a command that reported success. Every staleness rule
/// then compared against nothing while the file's presence made the baseline look
/// established.
#[test]
fn a_directory_lock_does_not_manufacture_an_empty_baseline() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::create_dir(dir.path().join("sub")).unwrap();
    fs::write(dir.path().join("sub").join("a.md"), "# A").unwrap();
    fs::write(dir.path().join("index.md"), "[sub](sub)").unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "sub"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        !common::lock_path(dir.path()).exists(),
        "a lock that wrote nothing must not create a lockfile"
    );
}

/// Every path is validated before any lock entry changes. A valid file must not
/// hide a directory operand that cannot be locked.
#[test]
fn a_directory_in_a_batch_prevents_every_write() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("a.md"), "# A").unwrap();
    fs::create_dir(dir.path().join("sub")).unwrap();
    fs::write(dir.path().join("sub").join("b.md"), "# B").unwrap();
    lock_all(dir.path());
    fs::write(dir.path().join("a.md"), "# A changed").unwrap();
    let before = fs::read_to_string(common::lock_path(dir.path())).unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "a.md", "sub/"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        fs::read_to_string(common::lock_path(dir.path())).unwrap(),
        before,
        "a failed batch must leave the baseline byte-identical"
    );
    assert!(
        check(dir.path()).contains("stale-node]: a.md"),
        "the valid path in a failed batch must remain stale"
    );
}

/// `lock` reports what it wrote, in both formats. Without it, a lock covering
/// five files and one covering none are indistinguishable without reading
/// `.drft/lock.toml` by hand.
#[test]
fn lock_reports_what_it_wrote() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "[setup](setup.md)").unwrap();
    fs::write(dir.path().join("setup.md"), "# Setup").unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "--all"])
        .output()
        .unwrap();
    // `--all` reports the count alone: it resolves nothing, so a per-node listing
    // would copy `.drft/lock.toml` and, on a large graph, contain thousands of lines.
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout, "locked 2 nodes\n", "stdout={stdout:?}");

    // A scoped lock names what it locked, which is how a resolution the caller did
    // not expect becomes visible at the moment it happens.
    let scoped = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "index.md"])
        .output()
        .unwrap();
    let scoped_out = String::from_utf8_lossy(&scoped.stdout);
    assert_eq!(
        scoped_out, "locked 1 node\n  locked  index.md\n",
        "stdout={scoped_out:?}"
    );

    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "--format",
            "json",
            "lock",
            "index.md",
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).expect("valid JSON");
    assert_eq!(v["locked"].as_array().unwrap().len(), 1);
    assert_eq!(v["locked"][0], "index.md");
    assert_eq!(v["dropped"].as_array().unwrap().len(), 0);
}

/// A bare name resolves to the exact directory the caller spelled, then fails
/// because a directory node is not lockable.
///
/// With both `docs/` and `docs.md` present, `drft lock docs` used to snapshot
/// `docs.md` — clearing its `stale-node` finding and writing a durable "this was
/// reviewed" claim against a file the caller never named, silently.
#[test]
fn a_bare_directory_remains_separate_from_a_dot_md_sibling() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::create_dir(dir.path().join("docs")).unwrap();
    fs::write(dir.path().join("docs.md"), "# Sibling").unwrap();
    fs::write(dir.path().join("docs").join("a.md"), "# A").unwrap();
    fs::write(
        dir.path().join("index.md"),
        "[a](docs/a.md) and [d](docs.md)",
    )
    .unwrap();
    lock_all(dir.path());

    fs::write(dir.path().join("docs.md"), "# Sibling CHANGED").unwrap();
    // The assertion has to name the finding, not the path. `index.md` links
    // `docs.md`, so the path appears in a `stale-edge` line whether or not
    // `docs.md` was wrongly locked — an assertion on the bare path passes with
    // the fix reverted, which makes it no test at all.
    assert!(check(dir.path()).contains("stale-node]: docs.md"));

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "docs"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("cannot lock directory node \"docs\""),
        "stderr={:?}",
        String::from_utf8_lossy(&output.stderr)
    );

    let after = check(dir.path());
    assert!(
        after.contains("stale-node]: docs.md"),
        "locking the directory `docs` must not snapshot the file `docs.md`: {after}"
    );
}

/// An argument with an extension resolves to that exact node. With both `a.md`
/// and `a.md.md` present, `lock a.md` must snapshot only `a.md`.
#[test]
fn scoped_lock_of_an_extensioned_path_selects_only_that_path() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("a.md"), "# A").unwrap();
    fs::write(dir.path().join("a.md.md"), "# A dot md").unwrap();
    lock_all(dir.path());

    fs::write(dir.path().join("a.md"), "# A edited").unwrap();
    fs::write(dir.path().join("a.md.md"), "# A dot md edited").unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "a.md"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let stdout = check(dir.path());
    assert!(
        !stdout.contains("stale-node]: a.md "),
        "a.md itself should have been locked, got: {stdout}"
    );
    assert!(
        stdout.contains("stale-node]: a.md.md"),
        "a.md.md must stay stale — it was not the named path, got: {stdout}"
    );
}

/// Zero paths is a usage error, not the whole graph. `drft lock $(cmd)` where
/// `cmd` printed nothing hands drft exactly this argv, so inferring "every node"
/// from it would turn a scoped invocation into a whole-graph review assertion
/// with nothing in the output saying so.
#[test]
fn lock_with_no_paths_errors_and_writes_nothing() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("a.md"), "# a").unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2), "usage error exits 2");
    assert!(
        !common::lock_path(dir.path()).exists(),
        "a refused lock must not write a lockfile"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("PATHS") && stderr.contains("--all"),
        "the error should name both remedies, got: {stderr}"
    );
}

/// The refusal leaves an existing lockfile untouched, so a mis-expanded command
/// cannot re-snapshot the baseline on its way to failing.
#[test]
fn lock_with_no_paths_leaves_an_existing_lockfile_alone() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("a.md"), "# a").unwrap();
    lock_all(dir.path());
    let before = fs::read_to_string(common::lock_path(dir.path())).unwrap();

    fs::write(dir.path().join("a.md"), "# a edited").unwrap();
    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));

    assert_eq!(
        fs::read_to_string(common::lock_path(dir.path())).unwrap(),
        before,
        "the lockfile should be byte-identical after a refused lock"
    );
    let stdout = check(dir.path());
    assert!(
        stdout.contains("stale-node]: a.md"),
        "the staleness the refused lock would have cleared must still be reported, got: {stdout}"
    );
}

/// `--all` names the whole-graph lock the bare form used to be: every node,
/// including ones never passed on the command line.
#[test]
fn lock_all_locks_every_node() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    for name in ["a", "b", "c"] {
        fs::write(dir.path().join(format!("{name}.md")), format!("# {name}")).unwrap();
    }
    lock_all(dir.path());

    for name in ["a", "b", "c"] {
        fs::write(
            dir.path().join(format!("{name}.md")),
            format!("# {name} edited"),
        )
        .unwrap();
    }

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "--all"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let stdout = check(dir.path());
    assert!(
        !stdout.contains("stale"),
        "--all should clear every node, got: {stdout}"
    );
}

/// `--all` and paths state two different scopes. Honoring either one silently
/// would be the same mis-scoped write the flag exists to prevent, so it errors.
#[test]
fn lock_all_with_paths_is_a_usage_error() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("a.md"), "# a").unwrap();
    fs::write(dir.path().join("b.md"), "# b").unwrap();
    lock_all(dir.path());
    fs::write(dir.path().join("a.md"), "# a edited").unwrap();
    fs::write(dir.path().join("b.md"), "# b edited").unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "--all", "a.md"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    let stdout = check(dir.path());
    assert!(
        stdout.contains("stale-node]: a.md") && stdout.contains("stale-node]: b.md"),
        "neither scope should have been written, got: {stdout}"
    );
}

/// Scope is a clap constraint, so its usage failure uses clap's stderr format
/// even when the caller requests JSON results.
#[test]
fn lock_with_no_paths_uses_claps_usage_error_channel() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("a.md"), "# a").unwrap();

    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "lock",
            "--format",
            "json",
        ])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.stdout.is_empty());
    assert!(
        stderr.contains("Usage:") && stderr.contains("--all"),
        "{stderr}"
    );
    assert!(!common::lock_path(dir.path()).exists());
}

/// `--all` has no short form. Spelling out the call that asserts whole-graph
/// review is the point, and a long flag is greppable — so a hook or CI check can
/// forbid `--all` while leaving scoped locks alone.
#[test]
fn lock_all_has_no_short_form() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("a.md"), "# a").unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "-a"])
        .output()
        .unwrap();

    assert!(
        !output.status.success(),
        "-a must not be an alias for --all"
    );
    assert!(
        !common::lock_path(dir.path()).exists(),
        "-a must not have locked anything"
    );
}

/// A path that used to be a file and is now a directory can still have its stale
/// entry dropped by naming it. That is the reviewed-deletion case a scoped lock
/// exists for, and the directory hint must not displace it.
#[test]
fn locking_a_path_that_became_a_directory_drops_its_entry() {
    let dir = TempDir::new().unwrap();
    fs::write(
        common::config_path(dir.path()),
        "[graphs.md]\nparser = \"markdown\"\nfiles = [\"**/*\"]\n",
    )
    .unwrap();
    fs::write(dir.path().join("notes"), "# Notes\n[i](index.md)\n").unwrap();
    fs::write(dir.path().join("index.md"), "# Index").unwrap();
    lock_all(dir.path());

    fs::remove_file(dir.path().join("notes")).unwrap();
    fs::create_dir(dir.path().join("notes")).unwrap();
    fs::write(dir.path().join("notes").join("x.md"), "# Inner").unwrap();
    assert!(check(dir.path()).contains("removed-edge"));

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "notes"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("dropped 1 entry"), "stdout={stdout:?}");
    assert!(stdout.contains("dropped notes"), "stdout={stdout:?}");

    let after = check(dir.path());
    assert!(
        !after.contains("removed-edge"),
        "naming the converted path must clear its finding: {after}"
    );
}

/// A lockfile that parses to zero entries is not refused — there is nothing in it
/// to lose, so a scoped lock merges into it exactly as it would in a repo that had
/// never been locked. `no-baseline` is what reports the empty baseline, at
/// `check`, where it can be promoted to an error.
///
/// The sequence this protects: a scoped lock clearing the last reviewed deletion
/// empties the file, and the next scoped lock must still work.
#[test]
fn a_scoped_lock_merges_into_an_empty_baseline() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("a.md"), "# A").unwrap();
    lock_all(dir.path());
    fs::write(common::lock_path(dir.path()), "").unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "a.md"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "an empty baseline has nothing to lose: stderr={:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let lockfile = fs::read_to_string(common::lock_path(dir.path())).unwrap();
    assert!(
        lockfile.contains("path = \"a.md\""),
        "lockfile={lockfile:?}"
    );
}

/// `drft lock --all` rewrites the lockfile even when the tree no longer has
/// anything to record. It is the rebuild: afterwards the file reflects the tree.
/// Skipping the write left stale entries reported as `removed-node` and
/// unclearable by the one command whose job is to rewrite the file.
#[test]
fn lock_all_rebuilds_even_when_nothing_is_lockable() {
    let dir = TempDir::new().unwrap();
    fs::write(
        common::config_path(dir.path()),
        "[graphs.md]\nparser = \"markdown\"\nfiles = [\"**/*.md\"]\n",
    )
    .unwrap();
    fs::write(dir.path().join("a.md"), "# A").unwrap();
    lock_all(dir.path());
    fs::remove_file(dir.path().join("a.md")).unwrap();

    lock_all(dir.path());
    let after = check(dir.path());
    assert!(
        !after.contains("removed-node"),
        "a rebuild must clear entries for files that are gone: {after}"
    );
}

/// A closed reader is not the command's failure, in either format.
///
/// `println!` panics on a broken pipe, so `drft lock --all | head` would abort
/// with exit 101 where the previously silent command exited 0. Two things make
/// this test real rather than decorative: the output has to exceed the pipe
/// buffer (64KB) or no SIGPIPE is ever delivered, and the exit code checked has
/// to be drft's own — a shell pipeline reports the exit of `head`, which is 0 no
/// matter how the writer died.
#[test]
fn lock_output_survives_a_closed_pipe() {
    for format in [vec![], vec!["--format", "json"]] {
        let dir = TempDir::new().unwrap();
        fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
        // Enough nodes that either rendering comfortably exceeds the pipe buffer.
        for i in 0..8000 {
            fs::write(dir.path().join(format!("n{i}.md")), "# Note").unwrap();
        }

        let mut args = vec!["-C", dir.path().to_str().unwrap()];
        args.extend(format.iter().copied());
        args.extend(["lock", "--all"]);

        let mut child = drft_bin()
            .args(&args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();

        // Close the read end while the writer is still producing.
        drop(child.stdout.take());
        let output = child.wait_with_output().unwrap();

        assert!(
            output.status.success(),
            "{format:?} aborted on a closed pipe: status={:?} stderr={:?}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// A path names only the exact node the caller supplied, relative to the
/// start directory.
#[test]
fn a_lock_path_does_not_fall_through_to_the_graph_root() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::create_dir(dir.path().join("docs")).unwrap();
    fs::write(dir.path().join("README.md"), "# Root").unwrap();
    fs::write(
        dir.path().join("docs").join("a.md"),
        "# A\n[r](../README.md)",
    )
    .unwrap();
    lock_all(dir.path());

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "docs/README.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let after = fs::read_to_string(common::lock_path(dir.path())).unwrap();

    // The same spelling from the graph root remains exact.
    let quiet = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "README.md"])
        .output()
        .unwrap();
    assert!(quiet.status.success());

    // Omitting `.md` never selects the Markdown file; it only suggests it.
    let convenience = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "README"])
        .output()
        .unwrap();
    assert_eq!(convenience.status.code(), Some(2));
    let convenience_err = String::from_utf8_lossy(&convenience.stderr);
    assert!(
        convenience_err.contains("did you mean \"README.md\"?"),
        "the correction must not be selected: stderr={convenience_err:?}"
    );
    let final_lock = fs::read_to_string(common::lock_path(dir.path())).unwrap();
    assert_eq!(
        after, final_lock,
        "failed locks must not rewrite the baseline"
    );
}

/// `drft lock --all` reports the entries its rebuild removes.
///
/// It never read the file it was replacing, so it answered `dropped: []` however
/// much it dropped. Widening an `ignore` pattern and rebuilding therefore took
/// entries out of the baseline in silence — the one remaining route to losing
/// coverage without being told.
#[test]
fn lock_all_reports_the_entries_it_drops() {
    let dir = TempDir::new().unwrap();
    let base = "[graphs.md]\nparser = \"markdown\"\nfiles = [\"**/*.md\"]\n";
    fs::write(common::config_path(dir.path()), base).unwrap();
    for name in ["a.md", "b.md", "c.md"] {
        fs::write(dir.path().join(name), "# Note").unwrap();
    }
    lock_all(dir.path());

    fs::write(
        common::config_path(dir.path()),
        "ignore = [\"b.md\", \"c.md\"]\n\n[graphs.md]\nparser = \"markdown\"\nfiles = [\"**/*.md\"]\n",
    )
    .unwrap();

    let output = drft_bin()
        .args([
            "-C",
            dir.path().to_str().unwrap(),
            "--format",
            "json",
            "lock",
            "--all",
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).expect("valid JSON");
    let dropped: Vec<&str> = v["dropped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d.as_str().unwrap())
        .collect();
    assert_eq!(
        dropped,
        vec!["b.md", "c.md"],
        "the rebuild removed two entries and must say so: {stdout}"
    );
}

/// Naming one path twice is one lock. A shell substitution concatenating two
/// diffs will do it, and a count that over-reports is the untrustworthy number
/// this report exists to replace.
#[test]
fn duplicate_paths_are_locked_once() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("a.md"), "# A").unwrap();
    lock_all(dir.path());

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "a.md", "./a.md"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.starts_with("locked 1 node\n"),
        "one path named twice is one lock: stdout={stdout:?}"
    );
}

/// A rebuild over a lockfile drft cannot read says its drop list is incomplete.
///
/// `--all` replaces the file regardless, which is correct — it is the rebuild.
/// But it cannot know what the unreadable bytes held, and reporting `dropped: []`
/// there would read as "nothing was dropped" when the truth is "I could not tell".
#[test]
fn a_rebuild_over_an_unreadable_lockfile_says_its_drops_are_unlisted() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("a.md"), "# A").unwrap();
    lock_all(dir.path());
    fs::write(common::lock_path(dir.path()), "not valid toml {{{").unwrap();

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "--all"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("replaced-unreadable-lock"),
        "an unlisted drop set must say so: stderr={stderr:?}"
    );
    // The rebuild is what fixes the file, so it must not also advise running it.
    assert!(
        !stderr.contains("unparseable-lock"),
        "a successful rebuild must not warn about the file it just replaced: {stderr:?}"
    );
}

/// A locked path that carries no content to snapshot, and is not a directory,
/// says why rather than reporting a silent success.
///
/// An escaping symlink is a node in the graph but has no hash and no outbound
/// edge, so it is never a lock entry — the same `locked 0 nodes` a directory used
/// to give with no explanation.
#[cfg(unix)]
#[test]
fn locking_a_path_with_nothing_to_snapshot_says_why() {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("index.md"), "# Index").unwrap();

    let outside = TempDir::new().unwrap();
    let target = outside.path().join("elsewhere.md");
    fs::write(&target, "# Elsewhere").unwrap();
    std::os::unix::fs::symlink(&target, dir.path().join("escaping.md")).unwrap();
    lock_all(dir.path());

    let output = drft_bin()
        .args(["-C", dir.path().to_str().unwrap(), "lock", "escaping.md"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.contains("locked 0 nodes"), "stdout={stdout:?}");
    assert!(
        stderr.contains("nothing-to-lock"),
        "a zero-node lock must say why: stderr={stderr:?}"
    );
}

/// A lock that finds another writer holding `.drft` waits for it, then merges
/// into the baseline that writer left rather than the one it would have read
/// first. Two scoped locks naming different files used to both report success
/// while the later rename discarded the earlier one's entry (#130).
///
/// The test plays the other writer itself, so the interleaving is fixed rather
/// than left to the scheduler: it holds the lock, waits for drft to say it is
/// waiting, swaps in the other writer's result, edits the named file again, and
/// only then releases.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_waiting_lock_merges_into_the_other_writers_baseline_and_keeps_its_own_snapshot() {
    use rustix::fs::{FlockOperation, Mode, OFlags, flock, open};
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    use std::sync::mpsc;
    use std::time::Duration;

    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::write(common::config_path(root), common::DEFAULT_CONFIG).unwrap();
    fs::write(root.join("a.md"), "# A\n").unwrap();
    fs::write(root.join("b.md"), "# B\n").unwrap();
    lock_all(root);
    fs::write(root.join("a.md"), "# A reviewed\n").unwrap();
    fs::write(root.join("b.md"), "# B reviewed\n").unwrap();

    // What the other writer will leave behind: b.md re-locked, a.md still stale.
    let lockfile = common::lock_path(root);
    let before = fs::read(&lockfile).unwrap();
    let output = drft_bin()
        .args(["-C", root.to_str().unwrap(), "lock", "b.md"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let theirs = fs::read(&lockfile).unwrap();
    fs::write(&lockfile, &before).unwrap();

    let held = open(
        root.join(".drft"),
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .unwrap();
    flock(&held, FlockOperation::NonBlockingLockExclusive).unwrap();

    let mut child = drft_bin()
        .args(["-C", root.to_str().unwrap(), "lock", "a.md"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = child.stderr.take().unwrap();
    let (announced, waiting) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut lines = Vec::new();
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.contains("waiting for another `drft lock`") {
                let _ = announced.send(true);
            }
            lines.push(line);
        }
        let _ = announced.send(false);
        lines
    });
    // The timeout only stops a hang; the notice, or its absence at exit, decides.
    let did_wait = waiting
        .recv_timeout(Duration::from_secs(60))
        .unwrap_or(false);
    if !did_wait {
        drop(held);
        let _ = child.wait();
        panic!(
            "drft lock must wait for the held writer lock, stderr={:?}",
            reader.join().unwrap()
        );
    }
    assert!(
        child.try_wait().unwrap().is_none(),
        "a lock announcing a wait must still be waiting"
    );
    assert_eq!(
        fs::read(&lockfile).unwrap(),
        before,
        "a waiting lock must not have written"
    );

    fs::write(&lockfile, &theirs).unwrap();
    fs::write(root.join("a.md"), "# A edited during the wait\n").unwrap();
    drop(held);

    assert!(child.wait().unwrap().success());
    reader.join().unwrap();

    let stdout = check(root);
    assert!(
        !stdout.contains("stale-node]: b.md"),
        "the other writer's b.md entry must survive, got: {stdout}"
    );
    let locked_a = |bytes: &[u8]| {
        drft::lock::Lock::from_toml(std::str::from_utf8(bytes).unwrap())
            .unwrap()
            .nodes["a.md"]
            .hash
            .clone()
    };
    assert_ne!(
        locked_a(&fs::read(&lockfile).unwrap()),
        locked_a(&theirs),
        "the waiting lock must have written its own a.md entry"
    );
    assert!(
        stdout.contains("stale-node]: a.md"),
        "a.md was snapshotted before the wait, so an edit made during it stays unreviewed, got: {stdout}"
    );
}

/// A `.drft` that cannot be opened for locking does not stop a lock that can
/// still write the baseline; the run says its write was unserialized.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn an_unlockable_state_directory_still_locks_and_says_it_is_unserialized() {
    use std::os::unix::fs::PermissionsExt;

    if rustix::process::geteuid().is_root() {
        // Root reads a directory whatever its mode, so the open cannot fail here.
        return;
    }
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::write(common::config_path(root), common::DEFAULT_CONFIG).unwrap();
    fs::write(root.join("a.md"), "# A\n").unwrap();
    lock_all(root);
    fs::write(root.join("a.md"), "# A edited\n").unwrap();

    // Search and write, but not read: the lock's own open fails while
    // replacing `.drft/lock.toml` still works.
    let state = root.join(".drft");
    fs::set_permissions(&state, fs::Permissions::from_mode(0o300)).unwrap();
    let output = drft_bin()
        .args(["-C", root.to_str().unwrap(), "lock", "a.md"])
        .output()
        .unwrap();
    fs::set_permissions(&state, fs::Permissions::from_mode(0o755)).unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr={stderr:?}");
    assert!(
        stderr.contains("hint[unserialized-lock]: .drft"),
        "stderr={stderr:?}"
    );
    let stdout = check(root);
    assert!(!stdout.contains("stale-node]: a.md"), "got: {stdout}");
}

/// Run `drft lock <args>` while this test holds the writer lock. Once drft says
/// it is waiting, call `meanwhile`, standing in for whatever another writer did
/// after this run's snapshot. Then release the lock and return the exit status
/// and stderr.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn lock_after_a_held_writer(
    root: &std::path::Path,
    args: &[&str],
    meanwhile: impl FnOnce(),
) -> (std::process::ExitStatus, String) {
    use rustix::fs::{FlockOperation, Mode, OFlags, flock, open};
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    use std::sync::mpsc;
    use std::time::Duration;

    let held = open(
        root.join(".drft"),
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .unwrap();
    flock(&held, FlockOperation::NonBlockingLockExclusive).unwrap();
    let mut child = drft_bin()
        .args(["-C", root.to_str().unwrap(), "lock"])
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = child.stderr.take().unwrap();
    let (announced, waiting) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut lines = Vec::new();
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.contains("waiting for another `drft lock`") {
                let _ = announced.send(true);
            }
            lines.push(line);
        }
        let _ = announced.send(false);
        lines.join("\n")
    });
    let did_wait = waiting
        .recv_timeout(Duration::from_secs(60))
        .unwrap_or(false);
    if !did_wait {
        drop(held);
        let _ = child.wait();
        panic!(
            "drft lock must wait for the held writer lock, stderr={:?}",
            reader.join().unwrap()
        );
    }
    meanwhile();
    let _ = flock(&held, FlockOperation::Unlock);
    drop(held);
    let status = child.wait().unwrap();
    (status, reader.join().unwrap())
}

/// Run a real `drft lock` for `args` against the current tree, keep the
/// lockfile it writes, and put the previous lockfile back.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn lockfile_after(root: &std::path::Path, args: &[&str]) -> Vec<u8> {
    let lockfile = common::lock_path(root);
    let before = fs::read(&lockfile).unwrap();
    let output = drft_bin()
        .args(["-C", root.to_str().unwrap(), "lock"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let after = fs::read(&lockfile).unwrap();
    fs::write(&lockfile, before).unwrap();
    after
}

/// A lock whose snapshot predates another run's lock of the same file's current
/// content refuses, rather than replacing that claim with its older one (#182).
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn an_older_snapshot_refuses_to_replace_a_newer_claim_on_the_same_file() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::write(common::config_path(root), common::DEFAULT_CONFIG).unwrap();
    fs::write(root.join("a.md"), "# A\n").unwrap();
    lock_all(root);

    // The other run will have locked a.md at v2.
    fs::write(root.join("a.md"), "# A v2\n").unwrap();
    let theirs = lockfile_after(root, &["a.md"]);
    // This run snapshots v1.
    fs::write(root.join("a.md"), "# A v1\n").unwrap();

    let lockfile = common::lock_path(root);
    let (status, stderr) = lock_after_a_held_writer(root, &["a.md"], || {
        fs::write(root.join("a.md"), "# A v2\n").unwrap();
        fs::write(&lockfile, &theirs).unwrap();
    });

    assert_eq!(status.code(), Some(2), "stderr={stderr}");
    assert!(
        stderr.contains("changed the entry for a.md"),
        "stderr={stderr}"
    );
    assert_eq!(
        fs::read(&lockfile).unwrap(),
        theirs,
        "the newer claim must stand"
    );
    let stdout = check(root);
    assert!(!stdout.contains("stale-node]: a.md"), "got: {stdout}");
}

/// A lock whose snapshot still has a file never writes it back over another
/// run's reviewed deletion of it (#182), scoped or whole-graph.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn an_older_snapshot_refuses_to_undo_a_reviewed_deletion() {
    for args in [&["z.md"][..], &["--all"][..]] {
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        fs::write(common::config_path(root), common::DEFAULT_CONFIG).unwrap();
        fs::write(root.join("a.md"), "# A\n").unwrap();
        fs::write(root.join("z.md"), "# Z\n").unwrap();
        lock_all(root);

        // The other run will have reviewed z.md's deletion and dropped its entry.
        fs::remove_file(root.join("z.md")).unwrap();
        let theirs = lockfile_after(root, &["z.md"]);
        // This run snapshots an edited z.md.
        fs::write(root.join("z.md"), "# Z edited\n").unwrap();

        let lockfile = common::lock_path(root);
        let (status, stderr) = lock_after_a_held_writer(root, args, || {
            fs::remove_file(root.join("z.md")).unwrap();
            fs::write(&lockfile, &theirs).unwrap();
        });

        assert_eq!(status.code(), Some(2), "{args:?}: stderr={stderr}");
        assert!(
            stderr.contains("changed the entry for z.md"),
            "{args:?}: stderr={stderr}"
        );
        assert_eq!(
            fs::read(&lockfile).unwrap(),
            theirs,
            "{args:?}: the reviewed deletion must stand"
        );
        let stdout = check(root);
        assert!(
            !stdout.contains("removed-node]: z.md"),
            "{args:?}: got: {stdout}"
        );
    }
}

/// A whole-graph lock whose snapshot predates a file never drops another run's
/// claim on that file once it exists (#182).
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn an_older_whole_graph_snapshot_refuses_to_drop_a_newer_claim() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::write(common::config_path(root), common::DEFAULT_CONFIG).unwrap();
    fs::write(root.join("a.md"), "# A\n").unwrap();
    lock_all(root);

    // The other run will have locked z.md, created after this run's snapshot.
    fs::write(root.join("z.md"), "# Z\n").unwrap();
    let theirs = lockfile_after(root, &["z.md"]);
    fs::remove_file(root.join("z.md")).unwrap();

    let lockfile = common::lock_path(root);
    let (status, stderr) = lock_after_a_held_writer(root, &["--all"], || {
        fs::write(root.join("z.md"), "# Z\n").unwrap();
        fs::write(&lockfile, &theirs).unwrap();
    });

    assert_eq!(status.code(), Some(2), "stderr={stderr}");
    assert!(
        stderr.contains("changed the entry for z.md"),
        "stderr={stderr}"
    );
    assert_eq!(
        fs::read(&lockfile).unwrap(),
        theirs,
        "the newer claim must stand"
    );
}

/// A lock that saw a link target missing never erases another run's claim on
/// that link after the target appeared (#182).
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn an_older_snapshot_refuses_to_erase_a_claim_on_a_target_that_appeared() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::write(common::config_path(root), common::DEFAULT_CONFIG).unwrap();
    fs::write(root.join("a.md"), "# A\n\n[n](new.md)\n").unwrap();
    lock_all(root);

    // The other run will have locked a.md and new.md once new.md existed.
    fs::write(root.join("new.md"), "# New\n").unwrap();
    let theirs = lockfile_after(root, &["a.md", "new.md"]);
    fs::remove_file(root.join("new.md")).unwrap();

    let lockfile = common::lock_path(root);
    let (status, stderr) = lock_after_a_held_writer(root, &["a.md"], || {
        fs::write(root.join("new.md"), "# New\n").unwrap();
        fs::write(&lockfile, &theirs).unwrap();
    });

    assert_eq!(status.code(), Some(2), "stderr={stderr}");
    assert_eq!(
        fs::read(&lockfile).unwrap(),
        theirs,
        "the claim on a.md → new.md must stand"
    );
}

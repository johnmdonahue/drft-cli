mod common;

use common::drft_bin;
use std::fs;
use tempfile::TempDir;

const LEGACY_CONFIG: &str = "\
[experimental.usage]
enabled = true

[graphs.markdown]
parser = \"markdown\"
files = [\"**/*.md\"]
";

fn run(root: &std::path::Path, home: &std::path::Path, args: &[&str]) -> std::process::Output {
    drft_bin()
        .env("HOME", home)
        .env("XDG_CACHE_HOME", home.join("cache"))
        .args(["-C", root.to_str().unwrap()])
        .args(args)
        .output()
        .unwrap()
}

/// `run`, failing the test instead of hanging when the command blocks — as one
/// reading a named pipe does.
#[cfg(unix)]
fn run_bounded(
    root: &std::path::Path,
    home: &std::path::Path,
    args: &[&str],
) -> std::process::Output {
    let mut child = drft_bin()
        .env("HOME", home)
        .env("XDG_CACHE_HOME", home.join("cache"))
        .args(["-C", root.to_str().unwrap()])
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while child.try_wait().unwrap().is_none() {
        if std::time::Instant::now() > deadline {
            child.kill().unwrap();
            panic!("{args:?} blocked reading through the lockfile link");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    child.wait_with_output().unwrap()
}

#[test]
fn every_repository_command_rejects_the_legacy_layout_without_mutation() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    fs::write(dir.path().join("drft.toml"), LEGACY_CONFIG).unwrap();
    fs::write(dir.path().join("drft.lock"), "legacy baseline sentinel\n").unwrap();
    fs::write(dir.path().join("doc.md"), "# Doc\n").unwrap();

    let commands: &[&[&str]] = &[
        &["config", "--show-ignores"],
        &["graph"],
        &["nodes", "--all"],
        &["edges", "--all"],
        &["impact", "doc.md"],
        &["check"],
        &["lock", "doc.md"],
        &["lock", "--all"],
    ];

    for command in commands {
        for json in [false, true] {
            let mut args = Vec::new();
            if json {
                args.extend(["--format", "json"]);
            }
            args.extend_from_slice(command);
            let output = run(dir.path(), home.path(), &args);
            assert_eq!(output.status.code(), Some(2), "args={args:?}");
            assert!(output.stdout.is_empty(), "args={args:?}");
            let stderr = String::from_utf8(output.stderr).unwrap();
            if json {
                let error: serde_json::Value = serde_json::from_str(stderr.trim()).unwrap();
                assert_eq!(error["exit_code"], 2);
                assert_eq!(error["hints"], serde_json::json!([]));
                assert!(
                    error["error"]
                        .as_str()
                        .unwrap()
                        .contains("manual migration")
                );
            } else {
                assert!(stderr.starts_with("error: legacy drft project files"));
            }
        }
    }

    assert_eq!(
        fs::read(dir.path().join("drft.toml")).unwrap(),
        LEGACY_CONFIG.as_bytes()
    );
    assert_eq!(
        fs::read(dir.path().join("drft.lock")).unwrap(),
        b"legacy baseline sentinel\n"
    );
    assert!(!dir.path().join(".drft").exists());
    assert!(!home.path().join("cache/drft/usage").exists());
}

#[test]
fn a_legacy_lock_never_degrades_to_a_missing_baseline_or_gets_rebuilt() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    fs::write(
        common::config_path(dir.path()),
        common::MARKDOWN_ONLY_CONFIG,
    )
    .unwrap();
    fs::write(dir.path().join("drft.lock"), "legacy baseline sentinel\n").unwrap();
    fs::write(dir.path().join("doc.md"), "# Doc\n").unwrap();

    for command in [
        &["check"][..],
        &["impact", "doc.md"],
        &["lock", "doc.md"],
        &["lock", "--all"],
    ] {
        let output = run(dir.path(), home.path(), command);
        assert_eq!(output.status.code(), Some(2), "command={command:?}");
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("move `drft.lock` to `.drft/lock.toml`"));
        assert!(!stderr.contains("no-baseline"));
    }

    assert_eq!(
        fs::read(dir.path().join("drft.lock")).unwrap(),
        b"legacy baseline sentinel\n"
    );
    assert!(!dir.path().join(".drft/lock.toml").exists());
}

#[test]
fn coexistence_reports_both_conflicts_and_selects_neither() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    fs::write(
        common::config_path(dir.path()),
        common::MARKDOWN_ONLY_CONFIG,
    )
    .unwrap();
    fs::write(common::lock_path(dir.path()), "current baseline\n").unwrap();
    fs::write(dir.path().join("drft.toml"), "legacy config\n").unwrap();
    fs::write(dir.path().join("drft.lock"), "legacy baseline\n").unwrap();

    let output = run(dir.path(), home.path(), &["check"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("both `drft.toml` and `.drft/config.toml` exist"));
    assert!(stderr.contains("both `drft.lock` and `.drft/lock.toml` exist"));
    assert_eq!(
        fs::read(common::lock_path(dir.path())).unwrap(),
        b"current baseline\n"
    );
    assert_eq!(
        fs::read(dir.path().join("drft.lock")).unwrap(),
        b"legacy baseline\n"
    );
}

#[test]
fn init_refuses_an_orphan_legacy_lock_and_preserves_it() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    fs::write(dir.path().join("drft.lock"), "legacy baseline sentinel\n").unwrap();

    let output = run(dir.path(), home.path(), &["init"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("move `drft.lock` to `.drft/lock.toml`")
    );
    assert_eq!(
        fs::read(dir.path().join("drft.lock")).unwrap(),
        b"legacy baseline sentinel\n"
    );
    assert!(!dir.path().join(".drft/config.toml").exists());
}

#[test]
fn init_preserves_a_current_lock_and_writes_only_the_config() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    fs::write(common::lock_path(dir.path()), "current baseline sentinel\n").unwrap();

    let output = run(dir.path(), home.path(), &["init"]);
    assert!(output.status.success());
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
    assert!(dir.path().join(".drft/config.toml").is_file());
    assert_eq!(
        fs::read(common::lock_path(dir.path())).unwrap(),
        b"current baseline sentinel\n"
    );
}

#[test]
fn init_keeps_its_exact_directory_scope() {
    let outer = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    fs::write(outer.path().join("drft.toml"), LEGACY_CONFIG).unwrap();
    let child = outer.path().join("child");
    fs::create_dir(&child).unwrap();

    let output = run(&child, home.path(), &["init"]);
    assert!(output.status.success());
    assert!(child.join(".drft/config.toml").is_file());
    assert_eq!(
        fs::read(outer.path().join("drft.toml")).unwrap(),
        LEGACY_CONFIG.as_bytes()
    );
}

/// A start directory with a `.drft` component, or one that is not a directory,
/// is refused by every command that works on a root, and nothing is written.
#[test]
fn a_start_directory_that_cannot_be_a_root_is_refused() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    fs::write(
        common::config_path(dir.path()),
        common::MARKDOWN_ONLY_CONFIG,
    )
    .unwrap();
    fs::write(dir.path().join("doc.md"), "# Doc\n").unwrap();
    let state = dir.path().join(".drft");
    for args in [
        &["check"][..],
        &["init"],
        &["graph"],
        &["config", "--show-ignores"],
    ] {
        let output = run(&state, home.path(), args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("inside a .drft directory"), "{stderr}");

        let output = run(&dir.path().join("doc.md"), home.path(), args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("not a directory"), "{stderr}");
    }
    assert!(!state.join(".drft").exists());
}

/// The start directory is the project. A configuration and baseline in a
/// parent directory are not read, and the error names the directory drft ran in.
#[test]
fn a_configuration_above_the_start_directory_is_not_read() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    fs::write(
        common::config_path(dir.path()),
        common::MARKDOWN_ONLY_CONFIG,
    )
    .unwrap();
    fs::write(dir.path().join("doc.md"), "# Doc\n").unwrap();
    let child = dir.path().join("child");
    fs::create_dir(&child).unwrap();

    for args in [
        &["check"][..],
        &["lock", "../doc.md"],
        &["config", "--show-ignores"],
    ] {
        let output = run(&child, home.path(), args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("no .drft/config.toml in"), "{stderr}");
        assert!(stderr.contains("child"), "{stderr}");
        assert!(
            stderr.contains("Run drft from the project root, with paths relative to it; if this directory is the project root, run `drft init`."),
            "{stderr}"
        );
    }
    assert!(!dir.path().join(".drft/lock.toml").exists());
    assert!(!child.join(".drft").exists());
}

#[test]
fn absolute_operands_match_a_canonicalized_graph_root() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    fs::write(
        common::config_path(dir.path()),
        common::MARKDOWN_ONLY_CONFIG,
    )
    .unwrap();
    let document = dir.path().join("doc.md");
    fs::write(&document, "# Doc\n").unwrap();

    // `-C` canonicalizes its operand. Keep the ordinary spelling on Windows to
    // exercise its non-verbatim/verbatim prefix equivalence; elsewhere use the
    // canonical spelling so this test stays about graph-root matching rather
    // than an ancestor-directory symlink such as macOS's `/var`.
    let native = if cfg!(windows) {
        document.clone()
    } else {
        fs::canonicalize(&document).unwrap()
    }
    .to_str()
    .unwrap()
    .to_owned();
    let forward = native.replace('\\', "/");
    for operand in [&native, &forward] {
        let output = run(dir.path(), home.path(), &["lock", operand]);
        assert!(
            output.status.success(),
            "operand={operand:?}, stderr={}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fs::remove_file(&document).unwrap();
    let removed = run(dir.path(), home.path(), &["lock", &native]);
    assert!(
        removed.status.success(),
        "removed operand={native:?}, stderr={}",
        String::from_utf8_lossy(&removed.stderr)
    );
    assert!(
        !fs::read_to_string(common::lock_path(dir.path()))
            .unwrap()
            .contains("path = \"doc.md\"")
    );
}

/// A `.drft/lock.toml` symlink is refused before any read, whatever it names.
/// The configuration symlink beside it, which dx-style mounts rely on, still
/// loads.
#[cfg(unix)]
#[test]
fn a_symlinked_lockfile_is_refused_before_any_command_reads_it() {
    let project = TempDir::new().unwrap();
    let outside = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    let state = project.path().join(".drft");
    fs::create_dir(&state).unwrap();
    fs::write(
        outside.path().join("config.toml"),
        common::MARKDOWN_ONLY_CONFIG,
    )
    .unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("config.toml"),
        state.join("config.toml"),
    )
    .unwrap();
    fs::write(project.path().join("doc.md"), "# Doc\n").unwrap();

    // Unlinked lockfile: the configuration link works.
    let ok = run(project.path(), home.path(), &["check"]);
    assert_eq!(
        ok.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );

    // A named pipe as the target: any read through the link would block.
    let pipe = outside.path().join("lock.toml");
    let status = std::process::Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .unwrap();
    assert!(status.success());
    std::os::unix::fs::symlink(&pipe, state.join("lock.toml")).unwrap();

    for args in [
        &["check"][..],
        &["graph"],
        &["nodes", "--all"],
        &["edges", "--all"],
        &["impact", "doc.md"],
        &["lock", "--all"],
        &["lock", "doc.md"],
        &["config", "--show-ignores"],
    ] {
        let output = run_bounded(project.path(), home.path(), args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("`.drft/lock.toml` is a symlink"),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert!(
        fs::symlink_metadata(state.join("lock.toml"))
            .unwrap()
            .file_type()
            .is_symlink(),
        "a refused lock must not replace the link"
    );

    // The refusal wins over a missing configuration.
    fs::remove_file(state.join("config.toml")).unwrap();
    let missing = run_bounded(project.path(), home.path(), &["check"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("`.drft/lock.toml` is a symlink"));

    // A legacy layout still wins: its migration guidance comes first.
    fs::write(project.path().join("drft.lock"), "").unwrap();
    let legacy = run_bounded(project.path(), home.path(), &["check"]);
    assert_eq!(legacy.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&legacy.stderr).contains("drft.lock"));
}

/// A named pipe at the lockfile path itself, with no link, is refused where the
/// lockfile is read rather than blocking the run.
#[cfg(unix)]
#[test]
fn a_lockfile_that_is_not_a_regular_file_is_refused_when_read() {
    let project = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    fs::write(
        common::config_path(project.path()),
        common::MARKDOWN_ONLY_CONFIG,
    )
    .unwrap();
    fs::write(project.path().join("doc.md"), "# Doc\n").unwrap();
    let pipe = project.path().join(".drft/lock.toml");
    let status = std::process::Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .unwrap();
    assert!(status.success());

    for args in [&["check"][..], &["impact", "doc.md"], &["lock", "doc.md"]] {
        let output = run_bounded(project.path(), home.path(), args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("not a regular file"),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    // Commands that never read the lockfile are unaffected.
    let nodes = run_bounded(project.path(), home.path(), &["nodes", "--all"]);
    assert_eq!(nodes.status.code(), Some(0));
}

#[cfg(unix)]
#[test]
fn a_symlinked_state_directory_cannot_redirect_init_or_lock_writes() {
    let project = TempDir::new().unwrap();
    let outside = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    std::os::unix::fs::symlink(outside.path(), project.path().join(".drft")).unwrap();

    let init = run(project.path(), home.path(), &["init"]);
    assert_eq!(init.status.code(), Some(2));
    assert!(init.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&init.stderr)
            .contains("`.drft` must be a directory within the project")
    );
    assert!(!outside.path().join("config.toml").exists());

    fs::write(
        outside.path().join("config.toml"),
        common::MARKDOWN_ONLY_CONFIG,
    )
    .unwrap();
    fs::write(project.path().join("doc.md"), "# Doc\n").unwrap();
    let lock = run(project.path(), home.path(), &["lock", "--all"]);
    assert_eq!(lock.status.code(), Some(2));
    assert!(lock.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&lock.stderr)
            .contains("`.drft` must be a directory within the project")
    );
    assert!(!outside.path().join("lock.toml").exists());
}

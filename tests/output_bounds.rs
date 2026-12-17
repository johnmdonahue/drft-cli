mod common;

use common::drft_bin;
use std::fs;
use tempfile::TempDir;

fn fixture() -> TempDir {
    let dir = TempDir::new().unwrap();
    fs::write(common::config_path(dir.path()), common::DEFAULT_CONFIG).unwrap();
    fs::write(dir.path().join("seed.md"), "# Sééd\n").unwrap();
    fs::write(dir.path().join("dependent.md"), "[seed](seed.md)\n").unwrap();
    dir
}

fn assert_exact_boundary(dir: &TempDir, args: &[&str], json_error: bool) {
    let baseline = drft_bin()
        .arg("-C")
        .arg(dir.path())
        .args(args)
        .output()
        .unwrap();
    assert!(
        baseline.status.success(),
        "baseline {args:?} failed: {}",
        String::from_utf8_lossy(&baseline.stderr)
    );
    let bytes = baseline.stdout.len();
    assert!(bytes > 0);

    let exact = drft_bin()
        .arg("-C")
        .arg(dir.path())
        .args(args)
        .args(["--max-bytes", &bytes.to_string()])
        .output()
        .unwrap();
    assert!(exact.status.success(), "exact budget failed for {args:?}");
    assert_eq!(exact.stdout, baseline.stdout);

    let over = drft_bin()
        .arg("-C")
        .arg(dir.path())
        .args(args)
        .args(["--max-bytes", &(bytes - 1).to_string()])
        .output()
        .unwrap();
    assert_eq!(over.status.code(), Some(2), "{args:?}");
    assert!(over.stdout.is_empty(), "{args:?} emitted partial stdout");
    let stderr = String::from_utf8_lossy(&over.stderr);
    assert!(stderr.contains(&format!("{bytes} bytes")), "{stderr}");
    assert!(
        stderr.contains(&format!("--max-bytes {}", bytes - 1)),
        "{stderr}"
    );
    if json_error {
        let envelope: serde_json::Value = serde_json::from_slice(&over.stderr)
            .unwrap_or_else(|e| panic!("{args:?} did not emit a JSON error: {e}: {stderr}"));
        assert_eq!(envelope["exit_code"], 2);
    }
}

#[test]
fn every_read_surface_refuses_before_stdout_at_the_exact_utf8_boundary() {
    let dir = fixture();
    for (args, json_error) in [
        (vec!["nodes", "--all"], false),
        (vec!["--format", "json", "nodes", "--all"], true),
        (vec!["edges", "--all"], false),
        (vec!["--format", "json", "edges", "--all"], true),
        (vec!["graph"], false),
        (vec!["--format", "json", "graph"], true),
        (vec!["graph", "--raw"], true),
        (vec!["impact", "seed.md"], false),
        (vec!["--format", "json", "impact", "seed.md"], true),
    ] {
        assert_exact_boundary(&dir, &args, json_error);
    }
}

#[test]
fn a_json_hint_counts_toward_the_budget_and_a_text_hint_does_not() {
    let dir = fixture();
    let run = |format: &str, selectors: &[&str], budget: Option<usize>| {
        let mut command = drft_bin();
        command
            .arg("-C")
            .arg(dir.path())
            .args(["--format", format, "nodes"])
            .args(selectors);
        if let Some(bytes) = budget {
            command.args(["--max-bytes", &bytes.to_string()]);
        }
        command.output().unwrap()
    };
    // The second selector matches nothing, so the result is the same node set
    // with one zero-match-selector hint added to whatever the run already raises.
    let plain: &[&str] = &["seed.md"];
    let hinted: &[&str] = &["seed.md", "nothing/*.md"];

    let json_plain = run("json", plain, None);
    let json_hinted = run("json", hinted, None);
    let parse = |out: &[u8]| serde_json::from_slice::<serde_json::Value>(out).unwrap();
    assert_eq!(
        parse(&json_plain.stdout)["nodes"],
        parse(&json_hinted.stdout)["nodes"]
    );
    let names = |out: &[u8]| -> Vec<String> {
        parse(out)["hints"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hint| hint["name"].as_str().unwrap().to_string())
            .collect()
    };
    let mut expected = names(&json_plain.stdout);
    expected.push("zero-match-selector".to_string());
    let mut actual = names(&json_hinted.stdout);
    expected.sort();
    actual.sort();
    assert_eq!(actual, expected);
    let budget = Some(json_plain.stdout.len());
    assert!(run("json", plain, budget).status.success());
    let refused = run("json", hinted, budget);
    assert_eq!(refused.status.code(), Some(2), "the hint's bytes count");
    assert!(refused.stdout.is_empty());
    // The refusal says how much of the document was hints, so a caller does not
    // narrow the result when a hint is what pushed it over.
    let error = parse(&refused.stderr)["error"]
        .as_str()
        .unwrap()
        .to_string();
    let stated: usize = error
        .split(" of them in hints")
        .next()
        .and_then(|head| head.rsplit(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("no hint byte count in {error:?}"));
    // Re-rendered here with its hints emptied, rather than read back from the count.
    let mut bare_document = parse(&json_hinted.stdout);
    bare_document["hints"] = serde_json::json!([]);
    let bare = serde_json::to_string_pretty(&bare_document).unwrap().len() + 1;
    assert_eq!(stated, json_hinted.stdout.len() - bare, "{error}");
    // Without its hints the result fits this budget, so the advice leads with
    // resolving them, ahead of the command's own narrowing advice.
    assert!(
        error.contains("without the hints it would fit, so resolve what raised them, or narrow it"),
        "{error}"
    );
    // At exactly the size of the result with no hints, it would still fit; one
    // byte under, it no longer fits either way.
    let exact = run("json", hinted, Some(bare));
    let error = parse(&exact.stderr)["error"].as_str().unwrap().to_string();
    assert!(error.contains("without the hints it would fit"), "{error}");
    let tighter = run("json", hinted, Some(bare - 1));
    let error = parse(&tighter.stderr)["error"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        error.contains("even without the hints it would not fit, so narrow it"),
        "a result that does not fit without its hints gets only the narrowing advice: {error}"
    );

    let text_plain = run("text", plain, None);
    assert_eq!(
        run("text", hinted, None).stdout,
        text_plain.stdout,
        "text hints go to stderr"
    );
    let budget = Some(text_plain.stdout.len());
    assert!(
        run("text", hinted, budget).status.success(),
        "a text hint costs no stdout bytes"
    );
    // A refusal whose stdout carries no hints keeps the plain wording.
    let refused = run("text", hinted, Some(text_plain.stdout.len() - 1));
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(
        stderr.contains(&format!(
            "bytes, exceeding --max-bytes {}; narrow it",
            text_plain.stdout.len() - 1
        )),
        "{stderr}"
    );
}

#[test]
fn a_large_json_result_counts_its_hints_on_refusal_too() {
    // Large enough to raise large-projection, which re-renders the document
    // before the budget check.
    let dir = fixture();
    for i in 0..600 {
        fs::write(
            dir.path().join(format!("note-{i:04}.md")),
            "# A note long enough to pad its node\n",
        )
        .unwrap();
    }
    let args = |budget: Option<usize>| {
        let mut command = drft_bin();
        command.arg("-C").arg(dir.path()).args([
            "--format",
            "json",
            "nodes",
            "*.md",
            "nothing/*.md",
        ]);
        if let Some(bytes) = budget {
            command.args(["--max-bytes", &bytes.to_string()]);
        }
        command.output().unwrap()
    };
    let full = args(None);
    let document: serde_json::Value = serde_json::from_slice(&full.stdout).unwrap();
    let names: Vec<&str> = document["hints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hint| hint["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"large-projection"), "{names:?}");
    let refused = args(Some(full.stdout.len() - 1));
    assert_eq!(refused.status.code(), Some(2));
    let envelope: serde_json::Value = serde_json::from_slice(&refused.stderr).unwrap();
    let error = envelope["error"].as_str().unwrap();
    assert!(error.contains(" of them in hints"), "{error}");
}

#[test]
fn nodes_and_edges_require_an_explicit_base_set() {
    let dir = fixture();
    for command in ["nodes", "edges"] {
        let missing = drft_bin()
            .arg("-C")
            .arg(dir.path())
            .arg(command)
            .output()
            .unwrap();
        assert_eq!(missing.status.code(), Some(2));
        assert!(missing.stdout.is_empty());

        let conflict = drft_bin()
            .arg("-C")
            .arg(dir.path())
            .args([command, "--all", "seed.md"])
            .output()
            .unwrap();
        assert_eq!(conflict.status.code(), Some(2));
    }

    for (command, namespace, field) in [
        ("nodes", "markdown", "anchors"),
        ("edges", "markdown", "line"),
    ] {
        for filter in ["--namespace", "--field"] {
            let value = if filter == "--namespace" {
                namespace
            } else {
                field
            };
            let filtered_all = drft_bin()
                .arg("-C")
                .arg(dir.path())
                .args([command, "--all", filter, value])
                .output()
                .unwrap();
            assert!(
                filtered_all.status.success(),
                "{command} {filter} failed: {}",
                String::from_utf8_lossy(&filtered_all.stderr)
            );
        }
    }
}

#[test]
fn budget_errors_preserve_hints_in_the_formats_error_channel() {
    let dir = fixture();
    fs::write(
        common::config_path(dir.path()),
        format!(
            "{}\n[rules]\nnot-a-rule = \"warn\"\n",
            common::DEFAULT_CONFIG
        ),
    )
    .unwrap();

    let text = drft_bin()
        .arg("-C")
        .arg(dir.path())
        .args(["--color", "never", "nodes", "--all", "--max-bytes", "0"])
        .output()
        .unwrap();
    assert_eq!(text.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&text.stderr);
    assert!(stderr.starts_with("hint[unknown-rule]"), "{stderr}");
    assert_eq!(stderr.matches("hint[unknown-rule]").count(), 1);
    assert!(stderr.contains("\nerror: rendered output is"), "{stderr}");

    for args in [
        vec!["--format", "json", "nodes", "--all"],
        vec!["graph", "--raw"],
    ] {
        let output = drft_bin()
            .arg("-C")
            .arg(dir.path())
            .args(args)
            .args(["--max-bytes", "0"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        let envelope: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(envelope["exit_code"], 2);
        assert_eq!(envelope["hints"][0]["name"], "unknown-rule");
    }
}

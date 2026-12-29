//! Exercise the actual Bash steps from CI against local Git history.
use crate::common::{Env, commit_file, git};
use std::process::Command;

const CI: &str = include_str!("../.github/workflows/ci.yml");

fn script(job: &str) -> String {
    let job = CI.split_once(&format!("\n  {job}:")).unwrap().1;
    job.split_once("run: |\n")
        .unwrap()
        .1
        .lines()
        .take_while(|line| line.starts_with("          "))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn classify_push_and_pr() {
    let env = Env::new();
    let repo = &env.repo;
    let output = env.root.join("output");
    let classify = |event, before: &str, forced, expected| {
        std::fs::write(&output, "").unwrap();
        let result = Command::new("bash")
            .args(["-ec", &script("changes")])
            .current_dir(repo)
            .env("EVENT", event)
            .env("BEFORE", before)
            .env("FORCED", forced)
            .env("RUNNER_TEMP", &env.root)
            .env("GITHUB_OUTPUT", &output)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert_eq!(
            std::fs::read_to_string(&output).unwrap().trim(),
            format!("run={expected}")
        );
    };
    let push = |base: &str, expected| classify("push", base, "false", expected);
    let base = git(repo, &["rev-parse", "HEAD"]);
    commit_file(repo, "docs/sub/page", "text");
    commit_file(repo, ".hallmark/records", "record");
    let docs = commit_file(repo, "guide.md", "guide");
    push(&base, "docs");
    classify("push", &base, "true", "full");
    push(&"0".repeat(40), "full");
    push(&"a".repeat(40), "full");
    push(&docs, "full");
    commit_file(repo, "Cargo.toml", "version = \"1.2.3\"\n");
    commit_file(repo, "Cargo.lock", "version = \"1.2.3\"\n");
    let release = commit_file(repo, "CHANGELOG.md", "release");
    push(&docs, "version");
    push(&base, "full");
    classify("pull_request", "", "", "docs");
    let bump = commit_file(repo, "Cargo.toml", "version = \"1.2.4\"\n");
    push(&release, "version");
    classify("pull_request", "", "", "version");
    let code = commit_file(
        repo,
        "Cargo.lock",
        "version = \"1.2.4\"\nchecksum = \"x\"\n",
    );
    push(&bump, "full");
    classify("pull_request", "", "", "full");
    commit_file(repo, "src/nested.md", "text");
    push(&code, "full");
    commit_file(repo, "README.md", "another doc");
    push(&code, "full");
}

#[test]
fn macos_parts() {
    let parts = CI.split_once("\n  macos-parts:").unwrap().1;
    let parts = parts.split_once("\n  macos:").unwrap().0;
    for required in [
        "needs: changes",
        "github.event_name == 'push'",
        "needs.changes.result != 'success'",
        "needs.changes.outputs.run != 'docs' && needs.changes.outputs.run != 'version'",
        "runs-on: macos-15",
        "part: [1, 2, 3, 4]",
        "Swatinem/rust-cache@",
        "shared-key: macos",
        "github.ref == 'refs/heads/main' && matrix.part == 1",
        "cargo test --lib --bins --examples --test tui --no-fail-fast",
        "for f in $ONE $TWO $THREE; do skip+=(--skip \"$f\"); done",
        "cargo test --test suite --no-fail-fast -- \"${skip[@]}\"",
    ] {
        assert!(parts.contains(required), "{required}");
    }
    for filter in ["ONE", "TWO", "THREE"] {
        assert!(parts.contains(&format!(
            "cargo test --test suite --no-fail-fast -- ${filter}"
        )));
    }
}

#[test]
fn macos_required_check() {
    assert!(CI.contains("runs-on: macos-15"));
    assert!(!CI.contains("runs-on: macos-latest"));
    assert!(CI.contains("  macos:\n    name: test (macos-latest)"));
    assert!(CI.contains("needs: [changes, macos-parts]"));
    assert!(CI.contains("always() && github.event_name == 'push'"));
    let check = script("macos");
    for changes in ["success", "failure"] {
        for run in ["docs", "version", "full", ""] {
            for parts in ["success", "failure", "cancelled", "skipped"] {
                let result = Command::new("bash")
                    .args(["-ec", &check])
                    .env("CHANGES", changes)
                    .env("RUN", run)
                    .env("PARTS", parts)
                    .output()
                    .unwrap();
                let skip = changes == "success" && matches!(run, "docs" | "version");
                assert_eq!(
                    result.status.success(),
                    parts == "success" || (parts == "skipped" && skip),
                    "{changes} {run} {parts}"
                );
            }
        }
    }
}

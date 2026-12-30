//! Exercise the actual Bash steps from CI against local Git history.
use crate::common::{Env, commit_file, git};
use std::process::Command;

const CI: &str = include_str!("../.github/workflows/ci.yml");

#[test]
fn only_superseded_pull_requests_cancel() {
    assert!(CI.contains(
        "concurrency:\n  group: ci-${{ github.event_name == 'pull_request' && github.ref || github.run_id }}\n  cancel-in-progress: ${{ github.event_name == 'pull_request' }}\n"
    ));
}

fn job(name: &str) -> &'static str {
    let body = CI.split_once(&format!("\n  {name}:\n")).unwrap().1;
    &body[..=body.find("\n\n").unwrap()]
}

fn script(name: &str) -> String {
    job(name)
        .split_once("run: |\n")
        .unwrap()
        .1
        .lines()
        .take_while(|line| line.starts_with("          "))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn push_inputs() {
    let changes = job("changes");
    assert!(
        changes
            .contains("          fetch-depth: ${{ github.event_name == 'push' && '0' || '2' }}\n")
    );
    assert!(changes.contains(
        r#"      - id: scope
        env:
          EVENT: ${{ github.event_name }}
          BEFORE: ${{ github.event.before }}
          FORCED: ${{ github.event.forced }}
"#
    ));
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
    // A reachable sibling with a docs-only diff must still run everything.
    let tree = format!("{base}^{{tree}}");
    let sibling = git(repo, &["commit-tree", &tree, "-p", &base, "-m", "sibling"]);
    git(repo, &["branch", "sibling", &sibling]);
    push(&sibling, "full");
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

    let dependency = commit_file(
        repo,
        "Cargo.toml",
        "version = \"2.0.0\"\n[dependencies]\nfoo = \"1\"\n",
    );
    let deleted = commit_file(repo, "Cargo.toml", "version = \"2.0.1\"\n[dependencies]\n");
    push(&dependency, "full");

    commit_file(repo, "Cargo.toml", "version = \"2.0.2\"\n[dependencies]\n");
    let binary = commit_file(repo, "Cargo.lock", "binary\0content");
    push(&deleted, "full");

    // Set the index mode directly so the fixture also works on Windows.
    git(repo, &["update-index", "--chmod=+x", "Cargo.lock"]);
    commit_file(repo, "Cargo.toml", "version = \"2.0.3\"\n[dependencies]\n");
    push(&binary, "full");
}

/// The benchmark runs on every change, a version-only one too (ADR 0087).
#[test]
fn linux_always_benches_on_the_fake_runner_in_under_a_minute() {
    let (head, steps) = job("linux").split_once("    steps:\n").unwrap();
    // The job's own condition: only a cancelled run skips it.
    assert_eq!(
        head,
        "    name: test (ubuntu-latest)
    needs: changes
    if: ${{ !cancelled() }}
    runs-on: ubuntu-latest
    timeout-minutes: 30
"
    );
    for step in [
        r#"      - if: ${{ !contains(fromJSON('["docs", "version"]'), needs.changes.outputs.run) }}
        run: cargo test --all-targets --no-fail-fast
"#,
        // Nothing else builds the benchmark's `hall` there.
        "      - if: ${{ needs.changes.outputs.run == 'version' }}
        run: cargo build
",
    ] {
        assert!(steps.contains(step), "{step}");
    }
    // The whole step, the job's last: it has no condition of its own.
    let bench = "      - name: hall bench
        timeout-minutes: 1
        env:
          HALL_RUNNER: fake:tests/fixtures/bench/idea-to-story.json
        run: target/debug/hall bench
";
    assert!(steps.ends_with(bench), "{steps}");
    assert!(!CI.contains("--engine"));
}

#[test]
fn macos_parts() {
    let parts = job("macos-parts");
    for required in [
        r#"    needs: changes
    if: >-
      ${{ !cancelled() && github.event_name == 'push' &&
          (needs.changes.result != 'success' ||
           (needs.changes.outputs.run != 'docs' && needs.changes.outputs.run != 'version')) }}
    strategy:"#,
        "runs-on: macos-15",
        "part: [1, 2, 3, 4]",
        "Swatinem/rust-cache@",
        "shared-key: macos",
        "github.ref == 'refs/heads/main' && matrix.part == 1",
        r#"      - if: ${{ matrix.part == 4 }}
        run: |
          skip=()
          for f in $ONE $TWO $THREE; do skip+=(--skip "$f"); done
          cargo test --test suite --no-fail-fast -- "${skip[@]}"
      - if: ${{ !cancelled() && matrix.part == 4 }}
        run: cargo test --lib --bins --examples --test tui --no-fail-fast
"#,
    ] {
        assert!(parts.contains(required), "{required}");
    }
    for (part, filter) in [(1, "ONE"), (2, "TWO"), (3, "THREE")] {
        assert!(parts.contains(&format!(
            "      - if: ${{{{ matrix.part == {part} }}}}\n        run: cargo test --test suite --no-fail-fast -- ${filter}\n"
        )));
    }
}

#[test]
fn macos_required_check() {
    assert!(CI.contains("runs-on: macos-15"));
    assert!(!CI.contains("runs-on: macos-latest"));
    assert!(CI.contains(
        r#"  macos:
    name: test (macos-latest)
    needs: [changes, macos-parts]
    if: ${{ always() && github.event_name == 'push' }}
"#
    ));
    let macos = job("macos");
    assert!(macos.contains(
        r#"      - env:
          CHANGES: ${{ needs.changes.result }}
          RUN: ${{ needs.changes.outputs.run }}
          PARTS: ${{ needs.macos-parts.result }}
        run: |
"#
    ));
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

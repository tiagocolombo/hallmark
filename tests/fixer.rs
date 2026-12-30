//! Workstream C: `hall fixed` and the fixer worker (the Repair Shop), with
//! the fake runner. No test spends model usage.

use crate::c_support::*;
use crate::common::{Env, commit_file, git, p};
use insta::assert_json_snapshot;
use serde_json::{Value, json};

fn scrub(env: &Env, v: &Value) -> Value {
    let s = v.to_string().replace(&p(&env.root), "[root]");
    serde_json::from_str(&s).unwrap()
}

macro_rules! snap {
    ($name:expr, $value:expr) => {
        assert_json_snapshot!($name, $value, {
            ".created_at" => "[time]",
            ".state_since" => "[time]",
            ".sha" => "[sha]",
            ".hallmark" => "[sha]",
        });
    };
}

fn fixer_pass(env: &Env, script: &std::path::Path) -> Value {
    let r = env.hall_fake(
        &env.repo,
        script,
        &["daemon", "run", "--once", "--only", "fixer"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    r.json["steps"][0].clone()
}

#[test]
fn fixed_records_fixes_and_disputes() {
    let env = Env::initialized();
    let (id, wt, sha) = fixing_item(&env, "Retry webhooks");
    assert_eq!(state(&env, &id), "fixing");
    commit_file(
        &wt,
        "retry.rs",
        "fn retry() {\n    lock();\n    deliver();\n}\n",
    );
    let r = env.hall(
        &wt,
        &[
            "fixed",
            "f1",
            "--dispute",
            "F2",
            "--reason",
            "tests/retry.rs already covers a double retry",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["state"], "checks");
    assert_eq!(r.json["round"], 2);
    assert_eq!(r.json["changed"], true);
    assert_ne!(r.json["sha"], sha.as_str());
    snap!("c_fixed", scrub(&env, &r.json));

    // The journal has it, by `you` (HALL_ACTOR in tests), and a ticket waits.
    let fx = events(&env, &id, "fix_submitted");
    assert_eq!(fx.len(), 1);
    assert_eq!(fx[0]["actor"], "you");
    assert_eq!(fx[0]["fixes"], json!(["F1"]));
    let ticket: Value = serde_json::from_str(
        &std::fs::read_to_string(env.repo.join(format!(".git/hallmark/queue/{id}.json"))).unwrap(),
    )
    .unwrap();
    assert_eq!(ticket["round"], 2);
    assert_eq!(ticket["sha"], r.json["sha"]);

    // Repeating it is safe.
    let again = env.hall(
        &wt,
        &["fixed", "F1", "--dispute", "F2", "--reason", "same reason"],
    );
    assert_eq!(again.code, 0, "{}", again.stdout);
    assert_eq!(again.json["changed"], false);
    assert_eq!(events(&env, &id, "fix_submitted").len(), 1);

    // `hall findings` shows the claim and the dispute; the review settles them.
    let f = env.hall(&env.repo, &["findings", &id, "--all"]);
    let all = f.json["findings"].as_array().unwrap();
    assert_eq!(all[0]["claimed_by"], r.json["sha"]);
    assert_eq!(all[0]["status"], "open");
    assert_eq!(
        all[1]["dispute"],
        "tests/retry.rs already covers a double retry"
    );
}

#[test]
fn fixed_refuses_what_it_cannot_record() {
    let env = Env::initialized();
    let (id, wt) = env.new_item("Usage page");
    // Not in fixing.
    let r = env.hall(&wt, &["fixed", "F1"]);
    assert_eq!(r.code, 4, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "WRONG_STATE");
    assert!(!r.json["error"]["next"].as_array().unwrap().is_empty());

    let (id2, wt2, _) = fixing_item(&env, "Retry webhooks");
    let _ = id;
    // Nothing committed yet.
    for args in [vec!["fixed", "F1"], vec!["fixed"]] {
        let r = env.hall(&wt2, &args);
        assert_eq!(r.code, 4, "{}", r.stdout);
        assert_eq!(r.json["error"]["code"], "WRONG_STATE");
        let msg = r.json["error"]["message"].as_str().unwrap();
        assert!(msg.contains("nothing committed"), "{msg}");
    }
    let r = env.hall(&wt2, &["fixed", "F1", "--dispute", "F2", "--reason", "x"]);
    assert_eq!(r.code, 4, "{}", r.stdout);
    let msg = r.json["error"]["message"].as_str().unwrap();
    assert!(msg.contains("commit the fix first"), "{msg}");
    // Uncommitted changes.
    std::fs::write(wt2.join("retry.rs"), "fn retry() { lock(); }\n").unwrap();
    let r = env.hall(&wt2, &["fixed", "F1"]);
    assert_eq!(r.code, 4);
    assert_eq!(r.json["error"]["code"], "DIRTY_WORKTREE");
    git(&wt2, &["commit", "-qam", "fix F1"]);
    // Unknown and closed IDs are usage errors that list the open ones.
    let r = env.hall(&wt2, &["fixed", "F1", "F9"]);
    assert_eq!(r.code, 2, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "USAGE");
    let msg = r.json["error"]["message"].as_str().unwrap();
    assert!(
        msg.contains("F9") && msg.contains("open: F1, F2, F3"),
        "{msg}"
    );
    // A dispute needs a reason (clap), and a fix can't also be a dispute.
    let r = env.hall(&wt2, &["fixed", "--dispute", "F2"]);
    assert_eq!(r.code, 2);
    assert_eq!(r.json["error"]["code"], "USAGE");
    let r = env.hall(&wt2, &["fixed", "F2", "--dispute", "F2", "--reason", "x"]);
    assert_eq!(r.code, 2);
    // Nothing was recorded by any of that.
    assert!(events(&env, &id2, "fix_submitted").is_empty());
    assert_eq!(state(&env, &id2), "fixing");
}

#[test]
fn a_dispute_alone_needs_no_commit_unless_checks_failed() {
    let env = Env::initialized();
    let (id, wt, sha) = fixing_item(&env, "Retry webhooks");
    let r = env.hall(
        &wt,
        &[
            "fixed",
            "--dispute",
            "F1",
            "--reason",
            "the row is locked by the caller",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["sha"], sha.as_str());
    assert_eq!(state(&env, &id), "checks");

    // When the checks then fail at that commit, disputing isn't enough.
    append(
        &env,
        &id,
        "assayer",
        checks(
            &sha,
            2,
            false,
            vec![hallmark::event::CheckRun {
                command: "cargo test".into(),
                exit_code: 1,
                duration_ms: 10,
                log: None,
                cached: false,
            }],
        ),
    );
    assert_eq!(state(&env, &id), "fixing");
    let r = env.hall(&wt, &["fixed", "--dispute", "F2", "--reason", "x"]);
    assert_eq!(r.code, 4, "{}", r.stdout);
    let msg = r.json["error"]["message"].as_str().unwrap();
    assert!(msg.contains("checks failed"), "{msg}");
    commit_file(&wt, "retry.rs", "fn retry() { deliver(); }\n");
    let r = env.hall(&wt, &["fixed"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(state(&env, &id), "checks");
    assert_eq!(r.json["round"], 3);
}

#[test]
fn the_fixer_commits_and_records_the_fix_itself() {
    let env = Env::initialized();
    set_config(&env, "gates", "[\"cargo test\"]");
    // The repo widens the sandbox for its toolchain.
    let cfg = env.repo.join(".hallmark.toml");
    let text = std::fs::read_to_string(&cfg).unwrap();
    std::fs::write(
        &cfg,
        format!("{text}\n[sandbox]\nallow_write = [\"~/.cargo\"]\ndomains = [\"crates.io\"]\n"),
    )
    .unwrap();
    let (id, wt, _) = fixing_item(&env, "Retry webhooks");
    let script = env.script(json!([{
        "role": "fixer",
        "files": {"retry.rs": "fn retry() {\n    lock();\n    deliver();\n}\n"},
        "run": ["git add -A", "git commit -qm \"fix F1: lock before retrying\"", "{hall} fixed F1"],
        "structured": {"summary": "Locked the row.", "fixed": ["F1"], "disputed": []}
    }]));
    let step = fixer_pass(&env, &script);
    assert_eq!(step["progress"], "worked", "{step}");
    assert!(
        step["what"].as_str().unwrap().contains("resubmitted"),
        "{step}"
    );
    assert_eq!(state(&env, &id), "checks");
    let fx = events(&env, &id, "fix_submitted");
    assert_eq!(fx.len(), 1);
    assert_eq!(fx[0]["actor"], "fixer");
    assert_eq!(fx[0]["fixes"], json!(["F1"]));

    // The run: the fixer agent, in the worktree, accepting edits, with the
    // fix schema and only the tools it needs (plus the repo's gates).
    let calls = env.fake_calls();
    assert_eq!(calls.len(), 1);
    let c = &calls[0];
    assert_eq!(c["role"], "fixer");
    assert_eq!(c["room"], "repair");
    assert_eq!(c["agent"], "hallmark:fixer");
    assert_eq!(c["model"], "sonnet");
    assert_eq!(c["permission_mode"], "acceptEdits");
    assert_eq!(p(std::path::Path::new(c["cwd"].as_str().unwrap())), p(&wt));
    let schema: Value = serde_json::from_str(c["json_schema"].as_str().unwrap()).unwrap();
    assert_eq!(schema["title"], "Hallmark fix report");
    let tools: Vec<&str> = c["allowed_tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect();
    for t in [
        "Bash(git commit:*)",
        "Bash(hall fixed:*)",
        "Bash(cargo test:*)",
    ] {
        assert!(tools.contains(&t), "{t} in {tools:?}");
    }
    assert!(!tools.iter().any(|t| t.contains("push")));
    // The checks run the whole suite; the fixer runs the related tests
    // (ADR 0095).
    let prompt = c["prompt"].as_str().unwrap();
    let end = &prompt[prompt.find("## When you are done").unwrap()..];
    assert!(end.contains("Hallmark runs every one in full"), "{end}");
    assert!(end.contains("narrowed by adding arguments"), "{end}");
    assert!(end.contains("run the quick gates"), "{end}");
    // Confined: edits only in the worktree (acceptEdits, no bare rule), its
    // commands sandboxed with the repo's additions.
    crate::common::assert_confined(c);
    if !cfg!(windows) {
        let s = crate::common::run_settings(c);
        assert_eq!(
            s["sandbox"]["filesystem"]["allowWrite"],
            json!(["~/.cargo"])
        );
        assert_eq!(
            s["sandbox"]["network"]["allowedDomains"],
            json!(["crates.io"])
        );
    }
    // HALL_ACTOR marks its events; PATH starts with this `hall`'s directory.
    let env_vars = c["env"].as_array().unwrap();
    assert_eq!(env_vars[0], json!(["HALL_ACTOR", "fixer"]));
    let path = env_vars.iter().find(|v| v[0] == "PATH").unwrap()[1]
        .as_str()
        .unwrap();
    assert!(env_vars.contains(&json!(["HALL_HEADLESS", "1"])));
    let exe_dir = std::path::Path::new(env!("CARGO_BIN_EXE_hall"))
        .parent()
        .unwrap();
    assert_eq!(
        std::env::split_paths(path).next().unwrap(),
        exe_dir,
        "{path}"
    );
    let prompt = c["prompt"].as_str().unwrap();
    for s in [
        "F1 · major · correctness · retry.rs:3",
        "Double delivery",
        "`cargo test`",
        "hall fixed",
    ] {
        assert!(prompt.contains(s), "{s} in {prompt}");
    }
    // Blockers and majors come before minors and nits.
    assert!(prompt.find("### F1").unwrap() < prompt.find("### F2").unwrap());
    // Usage is booked to the Repair Shop.
    let usage = events(&env, &id, "usage");
    assert_eq!(usage[0]["room"], "repair");
    assert_eq!(usage[0]["role"], "fixer");
    // The lease is gone, so the assayer can take the item.
    assert!(
        !env.repo
            .join(format!(".git/hallmark/leases/{id}.json"))
            .exists()
    );
    // Nothing is left to fix.
    let step = fixer_pass(&env, &script);
    assert_eq!(step["progress"], "idle");
}

/// The fixer's check of its own diff (ADR 0114), as `text` gives it: the
/// diff's start and the three things to check.
fn assert_self_check(text: &str, from: &str) {
    assert!(text.contains(&format!("`git diff {from}`")), "{text}");
    for s in [
        "Check your whole diff once, in this run, before you submit",
        "`git status --short --untracked-files=all`",
        "Read every new file it lists",
        "Repair what you find in this run before submitting.",
        "has a test that fails without it",
        "the same mistake is fixed in sibling callers and code paths",
        "the docs and repo rules the fix touches still hold",
    ] {
        assert!(text.contains(s), "{s} in {text}");
    }
}

/// Runs one fixer pass that commits a change, and returns its prompt.
fn fix_prompt(env: &Env) -> String {
    set_config(env, "roles.fix.max_usd", "3.75");
    set_config(env, "roles.fix.timeout", r#""17m""#);
    let script = env.script(json!([{
        "role": "fixer",
        "files": {"retry.rs": "fn retry() { lock(); deliver(); /* more */ }\n"},
        "run": ["git add -A", "git commit -qm \"fix it\""],
        "structured": {"summary": "Fixed.", "fixed": [], "disputed": []}
    }]));
    let step = fixer_pass(env, &script);
    assert_eq!(step["progress"], "worked", "{step}");
    let calls = env.fake_calls();
    assert_eq!(calls.len(), 1, "the self-check adds no model run");
    assert_eq!(calls[0]["max_budget_usd"], 3.75);
    assert_eq!(calls[0]["timeout_secs"], 1020);
    calls[0]["prompt"].as_str().unwrap().to_string()
}

fn failed_fix_checks(env: &Env, id: &str, sha: &str) {
    use hallmark::event::{Body, CheckRun};
    append(
        env,
        id,
        "assayer",
        Body::Checks {
            sha: sha.into(),
            round: 2,
            passed: false,
            runs: vec![CheckRun {
                command: "cargo test".into(),
                exit_code: 101,
                duration_ms: 100,
                log: None,
                cached: false,
            }],
        },
    );
}

#[test]
fn the_fixer_checks_its_diff_from_the_last_reviewed_commit() {
    let env = Env::initialized();
    let (id, wt, reviewed) = fixing_item(&env, "Retry webhooks");
    // A fix that no review saw: its checks failed.
    commit_file(&wt, "retry.rs", "fn retry() { lock(); deliver(); }\n");
    let r = env.hall(&wt, &["fixed", "F1"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let unreviewed = r.json["sha"].as_str().unwrap();
    failed_fix_checks(&env, &id, unreviewed);
    let prompt = fix_prompt(&env);
    assert_self_check(&prompt, &reviewed);
    assert!(!prompt.contains(&format!("git diff {unreviewed}")));
    // Before the step that records the fix.
    assert!(
        prompt.find("3. Check your whole diff").unwrap()
            < prompt.find("4. Record the fix").unwrap()
    );
}

#[test]
fn without_a_reviewed_commit_the_fixer_checks_from_the_fork_point() {
    // The checks failed before any review.
    let env = Env::initialized();
    let fork = git(&env.repo, &["rev-parse", "main"]);
    failing_checks_item(&env, "Retry webhooks");
    // The base moved on since: its tip isn't in the branch's history.
    commit_file(&env.repo, "other.rs", "fn other() {}\n");
    assert_self_check(&fix_prompt(&env), &fork);

    // The branch was rewritten since the review.
    let env = Env::initialized();
    let fork = git(&env.repo, &["rev-parse", "main"]);
    let (_, wt, reviewed) = fixing_item(&env, "Retry webhooks");
    git(&wt, &["commit", "-q", "--amend", "-m", "rewritten"]);
    let prompt = fix_prompt(&env);
    assert_self_check(&prompt, &fork);
    assert!(!prompt.contains(&format!("git diff {reviewed}")));
}

#[test]
fn fixer_uses_the_remote_fork_when_the_local_base_is_missing() {
    let env = Env::initialized();
    let fork = git(&env.repo, &["rev-parse", "main"]);
    failing_checks_item(&env, "Retry webhooks");
    commit_file(&env.repo, "other.rs", "fn other() {}\n");
    git(
        &env.repo,
        &["update-ref", "refs/remotes/origin/main", "main"],
    );
    git(&env.repo, &["branch", "-m", "renamed"]);
    assert_self_check(&fix_prompt(&env), &fork);
}

#[test]
fn fixer_holds_without_a_fork_point_before_spending_a_run() {
    let env = Env::initialized();
    let (id, _, _) = failing_checks_item(&env, "Retry webhooks");
    git(&env.repo, &["branch", "-m", "renamed"]);
    let step = fixer_pass(&env, &env.script(json!([])));
    assert!(env.fake_calls().is_empty(), "{step}");
    let held = events(&env, &id, "held");
    let reason = held[0]["reason"].as_str().unwrap();
    assert!(
        reason.contains("fork point") && reason.contains("restore main"),
        "{reason}"
    );
}

#[test]
fn engines_that_hallmark_commits_for_get_the_self_check_too() {
    for engine in ["codex", "antigravity"] {
        let env = Env::initialized();
        set_config(&env, "roles.fix.engine", &format!(r#""{engine}""#));
        set_config(&env, "roles.fix.max_usd", "3.75");
        set_config(&env, "roles.fix.timeout", r#""17m""#);
        let (id, _, reviewed) = fixing_item(&env, "Scoped fix");
        let script = env.script(json!([{
            "role": "fixer", "files": {"retry.rs": "fn retry() { lock(); deliver(); }\n"},
            "structured": {"complete": true, "files": ["retry.rs"],
                "summary": "fix: lock before delivery", "fixed": ["F1"], "disputed": []}
        }]));
        let step = fixer_pass(&env, &script);
        assert_eq!(state(&env, &id), "checks", "{engine}: {step}");
        let calls = env.fake_calls();
        assert_eq!(calls.len(), 1, "{engine}");
        assert_eq!(calls[0]["max_budget_usd"], 3.75);
        assert_eq!(calls[0]["timeout_secs"], 1020);
        let prompt = calls[0]["prompt"].as_str().unwrap();
        assert_self_check(prompt, &reviewed);
        assert!(prompt.contains("uncommitted edits included"), "{prompt}");
        assert!(
            prompt.contains("before returning your fix report"),
            "{prompt}"
        );
        let system = calls[0]["system_prompt"].as_str().unwrap();
        for text in [system, prompt] {
            for conflict in [
                "Commit each fix",
                "Record the fix",
                "hall fixed --",
                "hall fixed F",
                "hall fixed <",
                "commit it",
                "git commit",
                "commit them",
                "commit your changes",
            ] {
                assert!(!text.contains(conflict), "{conflict} in {text}");
            }
        }
    }
}

#[test]
fn mediated_fixers_leave_submission_to_hallmark_when_all_findings_are_pending() {
    for engine in ["codex", "antigravity"] {
        let env = Env::initialized();
        set_config(&env, "roles.fix.engine", &format!(r#""{engine}""#));
        let (id, wt, _) = fixing_item(&env, "Retry webhooks");
        commit_file(&wt, "retry.rs", "fn retry() { lock(); deliver(); }\n");
        let r = env.hall(&wt, &["fixed", "F1", "F2", "F3"]);
        assert_eq!(r.code, 0, "{}", r.stdout);
        failed_fix_checks(&env, &id, r.json["sha"].as_str().unwrap());
        let script = env.script(json!([{
            "role": "fixer", "files": {"retry.rs": "fn retry() { lock(); deliver_once(); }\n"},
            "structured": {"complete": true, "files": ["retry.rs"],
                "summary": "Fix failing check.", "fixed": [], "disputed": []}
        }]));
        let step = fixer_pass(&env, &script);
        assert_eq!(state(&env, &id), "checks", "{engine}: {step}");
        let calls = env.fake_calls();
        let prompt = calls[0]["prompt"].as_str().unwrap();
        assert!(prompt.contains("`cargo test` exited 101"), "{prompt}");
        assert!(
            prompt.contains("pending review once checks pass: F1, F2, F3"),
            "{prompt}"
        );
        assert!(!prompt.contains("commit, and resubmit"), "{prompt}");
        assert!(!prompt.contains("hall fixed --item"), "{prompt}");
    }
}

#[test]
fn the_script_submits_from_the_fix_report() {
    let env = Env::initialized();
    let (id, _, _) = fixing_item(&env, "Retry webhooks");
    let script = env.script(json!([{
        "role": "fixer",
        "files": {"retry.rs": "fn retry() {\n    lock();\n    deliver();\n}\n"},
        "run": ["git add -A", "git commit -qm \"fix F1\""],
        "structured": {
            "summary": "Locked the row; F2 is covered.",
            "fixed": ["F1", "F9"],
            "disputed": [{"id": "F2", "reason": "tests/retry.rs covers it"}]
        }
    }]));
    let step = fixer_pass(&env, &script);
    assert_eq!(step["progress"], "worked", "{step}");
    assert_eq!(state(&env, &id), "checks");
    let fx = events(&env, &id, "fix_submitted");
    // F9 isn't a finding: dropped, not fatal.
    assert_eq!(fx[0]["fixes"], json!(["F1"]));
    assert_eq!(fx[0]["disputes"][0]["id"], "F2");
    assert_eq!(fx[0]["actor"], "fixer");
    // The fixer can't approve: the item went back to checks, nothing else.
    assert!(events(&env, &id, "hallmarked").is_empty());
}

#[test]
fn a_fixer_that_does_nothing_fails() {
    let env = Env::initialized();
    let (id, _, _) = fixing_item(&env, "Retry webhooks");
    let script = env.script(json!([
        {"role": "fixer", "structured": {"summary": "nothing to do", "fixed": ["F1"], "disputed": []}},
        {"role": "fixer", "fail": "timeout"}
    ]));
    let step = fixer_pass(&env, &script);
    assert!(
        step["what"].as_str().unwrap().contains("committed nothing"),
        "{step}"
    );
    // The second failure (a timeout, through the runner) holds the item.
    let step = fixer_pass(&env, &script);
    assert!(step["what"].as_str().unwrap().contains("held"), "{step}");
    let failed = events(&env, &id, "run_failed");
    assert_eq!(failed.len(), 2);
    assert_eq!(failed[1]["attempt"], 2);
    assert_eq!(events(&env, &id, "held")[0]["kind"], "run_failed");
}

#[test]
fn a_rate_limit_pauses_without_blaming_the_item() {
    let env = Env::initialized();
    let (id, _, _) = fixing_item(&env, "Retry webhooks");
    let script = env.script(json!([{"role": "fixer", "fail": "rate_limit"}]));
    let step = fixer_pass(&env, &script);
    assert_eq!(step["progress"], "pause", "{step}");
    assert!(events(&env, &id, "run_failed").is_empty());
}

#[test]
fn failing_checks_lead_the_prompt() {
    let env = Env::initialized();
    let (id, _, _) = failing_checks_item(&env, "Retry webhooks");
    let script = env.script(json!([{
        "role": "fixer",
        "files": {"retry.rs": "fn retry() { deliver(); }\n"},
        "run": ["git add -A", "git commit -qm \"fix checks\""],
        "structured": {"summary": "Fixed the failing test.", "fixed": [], "disputed": []}
    }]));
    let step = fixer_pass(&env, &script);
    assert_eq!(step["progress"], "worked", "{step}");
    let prompt = env.fake_calls()[0]["prompt"].as_str().unwrap().to_string();
    assert!(
        prompt.contains("## Failing checks (fix these first)"),
        "{prompt}"
    );
    assert!(prompt.contains("`cargo test` exited 101"));
    assert!(prompt.contains("test retry::twice ... FAILED"));
    assert!(prompt.contains("checks/r1.log"));
    assert!(
        !prompt.contains("test line 1\n"),
        "only the tail of the log"
    );
    assert_eq!(state(&env, &id), "checks");
    assert_eq!(events(&env, &id, "fix_submitted")[0]["fixes"], json!([]));
}

#[test]
fn failing_spec_check_log_is_condensed_in_the_fixer_prompt() {
    use hallmark::event::{Body, CheckRun};
    let env = Env::initialized();
    let (id, wt) = env.new_item("Fix lease race");
    commit_file(&wt, "lease.rs", "fn claim() {}\n");
    assert_eq!(env.hall(&wt, &["ready"]).code, 0);
    let sha = git(&wt, &["rev-parse", "HEAD"]);
    let checks_dir = env.repo.join(format!(".git/hallmark/items/{id}/checks"));
    std::fs::create_dir_all(&checks_dir).unwrap();
    let padding = "x".repeat(3000);
    let json_line = format!(
        "{{\"passed\":false,\"runner\":\"builtin\",\"checks\":[{{\"name\":\"Lease\",\"tla\":\"specs/Lease.tla\",\"cfg\":\"specs/Lease.cfg\",\"passed\":false,\"status\":\"invariant\",\"violated\":\"NoDoubleClaim\",\"generated\":42,\"distinct\":20,\"depth\":4,\"trace\":[{{\"step\":1,\"action\":null,\"changes\":{{\"pad\":\"{padding}\"}}}},{{\"step\":2,\"action\":\"ExpireLease\",\"changes\":{{\"holder\":\"none\"}}}}],\"duration_ms\":8}}],\"next\":[]}}"
    );
    std::fs::write(
        checks_dir.join("r1.log"),
        format!("# {id} round 1\n\n$ hall spec check\n{json_line}\n\n[exit 6 after 0.1s]\n"),
    )
    .unwrap();
    append(
        &env,
        &id,
        "assayer",
        Body::Checks {
            sha,
            round: 1,
            passed: false,
            runs: vec![CheckRun {
                command: "hall spec check".into(),
                exit_code: 6,
                duration_ms: 100,
                log: Some("checks/r1.log".into()),
                cached: false,
            }],
        },
    );
    let script = env.script(json!([{
        "role": "fixer",
        "files": {"lease.rs": "fn claim() { fence(); }\n"},
        "run": ["git add -A", "git commit -qm \"fix lease\""],
        "structured": {"summary": "Added fencing.", "fixed": [], "disputed": []}
    }]));
    let step = fixer_pass(&env, &script);
    assert_eq!(step["progress"], "worked", "{step}");
    let prompt = env.fake_calls()[0]["prompt"].as_str().unwrap().to_string();
    assert!(
        prompt.contains("FAIL spec Lease (invariant): NoDoubleClaim"),
        "{prompt}"
    );
    assert!(
        prompt.contains("2. ExpireLease: holder=\"none\""),
        "{prompt}"
    );
    assert!(!prompt.contains(&padding), "raw JSON should be condensed");
}

#[test]
fn an_external_engine_runs_in_the_worktree() {
    let env = Env::initialized();
    // The native path: cmd /C wants backslashes on Windows.
    let hall = hallmark::commands::new::shell_quote(env!("CARGO_BIN_EXE_hall"));
    // The engine commits and records the fix itself.
    set_config(
        &env,
        "fixer",
        &toml(&format!(
            "git commit -q --allow-empty -m \"fix F1 by the engine\" && {hall} fixed F1 --item {{id}}"
        )),
    );
    let (id, _, reviewed) = fixing_item(&env, "Retry webhooks");
    let script = env.script(json!([]));
    let step = fixer_pass(&env, &script);
    assert_eq!(step["progress"], "worked", "{step}");
    assert!(env.fake_calls().is_empty(), "no claude -p run");
    assert_eq!(state(&env, &id), "checks");
    let fx = events(&env, &id, "fix_submitted");
    assert_eq!(fx[0]["fixes"], json!(["F1"]));
    assert_eq!(fx[0]["actor"], "fixer");
    // It got the brief.
    let brief: Value = serde_json::from_str(
        &std::fs::read_to_string(
            env.repo
                .join(format!(".git/hallmark/items/{id}/fix-r1.json")),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(brief["round"], 1);
    assert_eq!(brief["findings"][0]["id"], "F1");
    assert_eq!(brief["diff_from"], reviewed.as_str());
    assert_self_check(brief["self_check"].as_str().unwrap(), &reviewed);
    assert!(
        brief["report_file"]
            .as_str()
            .unwrap()
            .ends_with("fix-r1.json.out")
    );
}

#[cfg(unix)]
#[test]
fn an_external_engine_can_report_instead() {
    let env = Env::initialized();
    set_config(
        &env,
        "fixer",
        &toml(
            "git commit -q --allow-empty -m fix && printf '%s' '{\"summary\":\"s\",\"fixed\":[\"F1\"],\"disputed\":[{\"id\":\"F3\",\"reason\":\"house style\"}]}' > {findings_file}.out",
        ),
    );
    let (id, _, _) = fixing_item(&env, "Retry webhooks");
    let step = fixer_pass(&env, &env.script(json!([])));
    assert_eq!(step["progress"], "worked", "{step}");
    let fx = events(&env, &id, "fix_submitted");
    assert_eq!(fx[0]["fixes"], json!(["F1"]));
    assert_eq!(fx[0]["disputes"][0]["id"], "F3");
}

#[test]
fn a_failing_engine_counts_as_a_failed_run() {
    let env = Env::initialized();
    set_config(&env, "fixer", &toml("git no-such-command"));
    let (id, _, _) = fixing_item(&env, "Retry webhooks");
    let step = fixer_pass(&env, &env.script(json!([])));
    assert!(
        step["what"].as_str().unwrap().contains("fix engine"),
        "{step}"
    );
    assert_eq!(events(&env, &id, "run_failed")[0]["attempt"], 1);
    assert_eq!(state(&env, &id), "fixing");
}

#[test]
fn the_repo_fix_skill_from_the_base_reaches_the_fixer() {
    let env = Env::initialized();
    let (_, _, _) = fixing_item(&env, "Retry webhooks");
    // Committed on the base after the item started: read when the fixer runs.
    let skill = env.repo.join(".hallmark/skills/hallmark-fix/SKILL.md");
    std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
    std::fs::write(
        &skill,
        "---\nmode: replace\n---\n\nFIX_SKILL_MARKER: run `make db-test` before `hall fixed`.\n",
    )
    .unwrap();
    git(&env.repo, &["add", "."]);
    git(&env.repo, &["commit", "-q", "-m", "fix skill"]);

    let script = env.script(json!([
        {"role": "fixer", "structured": {"summary": "nothing", "fixed": [], "disputed": []}}
    ]));
    fixer_pass(&env, &script);
    let prompt = env.fake_calls()[0]["prompt"].as_str().unwrap().to_string();
    let at = prompt
        .find("## This repository's `hallmark-fix` skill")
        .unwrap_or_else(|| panic!("{prompt}"));
    assert!(prompt.contains("replaces Hallmark's `hallmark-fix` skill"));
    assert!(prompt[at..].contains("FIX_SKILL_MARKER"));
    assert!(
        at < prompt.find("## When you are done").unwrap(),
        "before the closing steps"
    );
}

#[test]
fn an_extension_for_the_fixer_reaches_its_prompt() {
    let env = Env::initialized();
    let (_, _, _) = fixing_item(&env, "Retry webhooks");
    let r = env.hall(
        &env.repo,
        &["extensions", "enable", "mattpocock", "--role", "fixer"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(
        r.json["note"].is_null(),
        "only the reviewer waits for the base"
    );

    let script = env.script(json!([
        {"role": "fixer", "structured": {"summary": "nothing", "fixed": [], "disputed": []}}
    ]));
    fixer_pass(&env, &script);
    let prompt = env.fake_calls()[0]["prompt"].as_str().unwrap().to_string();
    let at = prompt
        .find("## Extensions\n")
        .unwrap_or_else(|| panic!("{prompt}"));
    assert!(prompt[at..].contains("for the fixer"));
    // Open correctness and evidence findings, gates green: `tdd` only.
    assert!(prompt[at..].contains("name=\"tdd\""));
    assert!(
        !prompt.contains("name=\"diagnosing-bugs\""),
        "no gate failed"
    );
    assert!(prompt[at..].contains("How it fits your role: Fix test-first"));
    assert!(!prompt.contains("name=\"code-review\""));
    assert!(
        at < prompt.find("## When you are done").unwrap(),
        "before the closing steps"
    );
}

#[test]
fn a_red_gate_brings_diagnosing_bugs_to_the_fixer_and_no_finding_leaves_out_tdd() {
    let env = Env::initialized();
    let (_, _, _) = failing_checks_item(&env, "Retry webhooks");
    let r = env.hall(
        &env.repo,
        &["extensions", "enable", "mattpocock", "--role", "fixer"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);

    let script = env.script(json!([
        {"role": "fixer", "structured": {"summary": "nothing", "fixed": [], "disputed": []}}
    ]));
    fixer_pass(&env, &script);
    let prompt = env.fake_calls()[0]["prompt"].as_str().unwrap().to_string();
    let at = prompt
        .find("## Extensions\n")
        .unwrap_or_else(|| panic!("{prompt}"));
    assert!(prompt[at..].contains("name=\"diagnosing-bugs\""));
    assert!(!prompt.contains("name=\"tdd\""), "no finding calls for it");
}

/// One assayer tick: runs the gates of an item in checks.
fn assayer_pass(env: &Env, script: &std::path::Path) -> Value {
    let r = env.hall_fake(
        &env.repo,
        script,
        &["daemon", "run", "--once", "--only", "assayer"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    r.json["steps"][0].clone()
}

#[test]
fn a_repo_that_sets_no_budget_holds_an_item_at_800k() {
    let env = Env::initialized();
    // No [budget] table at all: the default caps apply.
    let path = env.repo.join(".hallmark.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    let without = text.split("[budget]").next().unwrap().to_string();
    assert!(!without.contains("per_item"), "{without}");
    std::fs::write(&path, without).unwrap();
    git(&env.repo, &["commit", "-qam", "no budget"]);

    let (id, _, _) = fixing_item(&env, "Retry webhooks");
    append(
        &env,
        &id,
        "fixer",
        hallmark::event::Body::Usage(hallmark::event::Usage {
            source: "headless".into(),
            room: "repair".into(),
            role: "fixer".into(),
            model: "claude-sonnet-5".into(),
            input_tokens: 800_000,
            ..Default::default()
        }),
    );
    let script = env.script(json!([
        {"role": "fixer", "structured": {"summary": "s", "fixed": [], "disputed": []}}
    ]));
    let step = fixer_pass(&env, &script);
    assert!(step["what"].as_str().unwrap().contains("budget"), "{step}");
    assert!(env.fake_calls().is_empty(), "no run past the cap");
    let held = events(&env, &id, "held");
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0]["kind"], "budget");
    let reason = held[0]["reason"].as_str().unwrap();
    assert!(reason.contains("800k of 800k"), "{reason}");

    // `"none"` turns the cap off.
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{text}\n[budget]\nper_item = \"none\"\n")).unwrap();
    let r = env.hall(&env.repo, &["retry", &id, "--reason", "no cap"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let released = events(&env, &id, "released");
    assert!(
        released.last().unwrap()["granted_tokens"].is_null(),
        "retry saw a cap: {released:?}"
    );
    let step = fixer_pass(&env, &script);
    assert_eq!(env.fake_calls().len(), 1, "{step}");
    assert_eq!(events(&env, &id, "held").len(), 1);
}

#[test]
fn three_failed_checks_in_a_row_escalate() {
    let env = Env::initialized();
    // Fails under both `sh -c` and `cmd /C`.
    set_config(
        &env,
        "gates",
        "[\"git ls-files missing-file --error-unmatch\"]",
    );
    git(&env.repo, &["commit", "-qam", "a failing gate"]);
    let (id, _, _) = ready_item(&env, "Retry webhooks");
    // A fixer that commits a no-op every round: the gate never turns green.
    let noop = json!({
        "role": "fixer",
        "run": ["git commit -q --allow-empty -m \"no-op\""],
        "structured": {"summary": "Tried again.", "fixed": [], "disputed": []}
    });
    let script = env.script(json!([noop, noop, noop, noop]));

    for round in 1..=2 {
        let step = assayer_pass(&env, &script);
        assert!(
            step["what"].as_str().unwrap().contains("checks failed"),
            "{step}"
        );
        assert_eq!(state(&env, &id), "fixing");
        assert!(events(&env, &id, "held").is_empty(), "round {round}");
        let step = fixer_pass(&env, &script);
        assert_eq!(step["progress"], "worked", "{step}");
        assert_eq!(state(&env, &id), "checks");
    }
    // The third failure in a row escalates: held for you, kind `checks`.
    let step = assayer_pass(&env, &script);
    assert!(step["what"].as_str().unwrap().contains("held"), "{step}");
    assert_eq!(state(&env, &id), "fixing");
    let held = events(&env, &id, "held");
    assert_eq!(held.len(), 1);
    assert_eq!(held[0]["kind"], "checks");
    assert_eq!(held[0]["actor"], "assayer");
    let reason = held[0]["reason"].as_str().unwrap();
    assert!(reason.contains("3 times in a row"), "{reason}");
    // The fixer leaves it alone, and it waits in your office.
    assert_eq!(fixer_pass(&env, &script)["progress"], "idle");
    assert_eq!(env.fake_calls().len(), 2);
    let inbox = env.hall(&env.repo, &["inbox"]);
    let entries = inbox.json["entries"].as_array().unwrap();
    assert!(
        entries
            .iter()
            .any(|e| e["kind"] == "checks" && e["item"] == id.as_str()),
        "{}",
        inbox.stdout
    );

    // `hall retry` gives it another three rounds.
    let r = env.hall(&env.repo, &["retry", &id, "--reason", "one more go"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(fixer_pass(&env, &script)["progress"], "worked");
    let step = assayer_pass(&env, &script);
    assert!(
        step["what"].as_str().unwrap().contains("checks failed"),
        "{step}"
    );
    assert_eq!(events(&env, &id, "held").len(), 1);
}

#[test]
fn checks_that_pass_after_two_failures_leave_the_item_unheld() {
    let env = Env::initialized();
    // Fails until the fixer tracks fixed.txt.
    set_config(
        &env,
        "gates",
        "[\"git ls-files fixed.txt --error-unmatch\"]",
    );
    git(
        &env.repo,
        &["commit", "-qam", "a gate that needs fixed.txt"],
    );
    let (id, _, _) = ready_item(&env, "Retry webhooks");
    let noop = json!({
        "role": "fixer",
        "run": ["git commit -q --allow-empty -m \"no-op\""],
        "structured": {"summary": "Tried again.", "fixed": [], "disputed": []}
    });
    let fix = json!({
        "role": "fixer",
        "run": [
            "echo fixed> fixed.txt",
            "git add fixed.txt",
            "git commit -q -m \"add fixed.txt\""
        ],
        "structured": {"summary": "Got it.", "fixed": [], "disputed": []}
    });
    let script = env.script(json!([noop, fix]));

    for _ in 0..2 {
        let step = assayer_pass(&env, &script);
        assert!(
            step["what"].as_str().unwrap().contains("checks failed"),
            "{step}"
        );
        assert_eq!(fixer_pass(&env, &script)["progress"], "worked");
    }
    let step = assayer_pass(&env, &script);
    assert!(
        step["what"].as_str().unwrap().contains("checks passed"),
        "{step}"
    );
    assert_eq!(state(&env, &id), "review");
    assert!(events(&env, &id, "held").is_empty());
}

#[test]
fn max_check_failures_zero_never_holds() {
    let env = Env::initialized();
    set_config(
        &env,
        "gates",
        "[\"git ls-files missing-file --error-unmatch\"]",
    );
    set_config(&env, "max_check_failures", "0");
    git(&env.repo, &["commit", "-qam", "never hold"]);
    let (id, _, _) = ready_item(&env, "Retry webhooks");
    let noop = json!({
        "role": "fixer",
        "run": ["git commit -q --allow-empty -m \"no-op\""],
        "structured": {"summary": "Tried again.", "fixed": [], "disputed": []}
    });
    let script = env.script(json!([noop, noop, noop, noop]));
    for _ in 0..3 {
        let step = assayer_pass(&env, &script);
        assert!(
            step["what"].as_str().unwrap().contains("checks failed"),
            "{step}"
        );
        assert_eq!(fixer_pass(&env, &script)["progress"], "worked");
    }
    assert!(events(&env, &id, "held").is_empty());
}

#[test]
fn fixer_gets_failing_gate_section_read_only_checks_dir_and_surfaces_failure_details() {
    let env = Env::initialized();
    let (id, wt, sha) = fixing_item(&env, "Retry webhooks");
    // Round 1 fixer commits and claims F1, F2, F3 fixed, then round 2 checks
    // fail ONLY on gate 1 (`cargo fmt --check`) while gate 2 (`cargo test`)
    // passes with hundreds of lines of output at the end of the combined log.
    std::fs::write(wt.join("retry.rs"), "fn retry() { lock(); deliver(); }\n").unwrap();
    git(&wt, &["add", "-A"]);
    git(&wt, &["commit", "-q", "-m", "fix F1 F2 F3"]);
    let sha2 = hallmark::git::head(&wt).unwrap();
    assert_ne!(sha, sha2);
    append(
        &env,
        &id,
        "fixer",
        hallmark::event::Body::FixSubmitted {
            sha: sha2.clone(),
            fixes: vec!["F1".into(), "F2".into(), "F3".into()],
            disputes: vec![],
        },
    );
    let checks_dir = env.repo.join(format!(".git/hallmark/items/{id}/checks"));
    std::fs::create_dir_all(&checks_dir).unwrap();
    let mut combined = format!(
        "# {id} round 2: checks at {sha2}\n\n\
         $ cargo fmt --check\n\
         Diff in retry.rs:1:\n\
         -fn retry() {{ lock(); deliver(); }}\n\
         +fn retry() {{\n+    lock();\n+    deliver();\n+}}\n\n\
         [exit 1 after 0.2s]\n\n\
         $ cargo test\n"
    );
    for i in 1..=250 {
        combined.push_str(&format!("test passing_{i} ... ok\n"));
    }
    combined.push_str("\n[exit 0 after 10.0s]\n");
    std::fs::write(checks_dir.join("r2.log"), combined).unwrap();
    append(
        &env,
        &id,
        "assayer",
        hallmark::event::Body::Checks {
            sha: sha2,
            round: 2,
            passed: false,
            runs: vec![
                hallmark::event::CheckRun {
                    command: "cargo fmt --check".into(),
                    exit_code: 1,
                    duration_ms: 200,
                    log: Some("checks/r2.log".into()),
                    cached: false,
                },
                hallmark::event::CheckRun {
                    command: "cargo test".into(),
                    exit_code: 0,
                    duration_ms: 10_000,
                    log: Some("checks/r2.log".into()),
                    cached: false,
                },
            ],
        },
    );

    // Attempt 1 fails without committing (e.g. sandbox blocked a command) and
    // returns a summary explaining why. Attempt 2 sees the prior failure and
    // also fails -> held reason preserves both the failing gate and summary.
    let script = env.script(json!([
        {
            "role": "fixer",
            "structured": {
                "summary": "Sandbox blocked cargo fmt in this run.",
                "fixed": [],
                "disputed": []
            }
        },
        {
            "role": "fixer",
            "structured": {
                "summary": "Still blocked by sandbox.",
                "fixed": [],
                "disputed": []
            }
        }
    ]));
    let step1 = fixer_pass(&env, &script);
    assert_eq!(step1["progress"], "worked", "{step1}");
    let step2 = fixer_pass(&env, &script);
    assert!(step2["what"].as_str().unwrap().contains("held"), "{step2}");

    let calls = env.fake_calls();
    assert_eq!(calls.len(), 2);

    // 1. Prompt contains the failing gate's diff, NOT the 250 passing tests at
    //    the tail of the combined log.
    let p1 = calls[0]["prompt"].as_str().unwrap();
    assert!(p1.contains("Diff in retry.rs:1:"), "{p1}");
    assert!(!p1.contains("test passing_250"), "{p1}");
    // 2. Already-claimed findings aren't falsely shown as rejected by review.
    assert!(p1.contains("None left to fix right now"), "{p1}");
    assert!(!p1.contains("the reviewer still sees it open"), "{p1}");
    // 3. The item's checks/ directory is granted via --add-dir, with Edit and
    //    Write denied inside it so acceptEdits stays confined to the worktree.
    crate::common::assert_confined(&calls[0]);
    let args: Vec<&str> = calls[0]["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    let add_idx = args
        .iter()
        .position(|a| *a == "--add-dir")
        .unwrap_or_else(|| panic!("expected --add-dir in {args:?}"));
    assert!(
        args[add_idx + 1].ends_with("checks"),
        "expected item checks dir: {}",
        args[add_idx + 1]
    );
    let s = crate::common::run_settings(&calls[0]);
    let deny = s["permissions"]["deny"].to_string();
    assert!(
        deny.contains("Edit(") && deny.contains("checks/**"),
        "{deny}"
    );
    assert!(
        deny.contains("Write(") && deny.contains("checks/**"),
        "{deny}"
    );
    // 4. Attempt 2 is told why attempt 1 failed.
    let p1 = calls[0]["prompt"].as_str().unwrap();
    assert!(!p1.contains("Previous fix attempt failed"), "{p1}");
    let p2 = calls[1]["prompt"].as_str().unwrap();
    assert!(p2.contains("## Previous fix attempt failed"), "{p2}");
    assert!(p2.contains("Sandbox blocked cargo fmt"), "{p2}");
    // 5. The hold reason keeps the failing check command and the fixer summary.
    let held = events(&env, &id, "held");
    assert_eq!(held.len(), 1);
    let reason = held[0]["reason"].as_str().unwrap();
    assert!(reason.contains("cargo fmt --check"), "{reason}");
    assert!(reason.contains("Still blocked by sandbox."), "{reason}");
}

#[test]
fn codex_fixer_submits_only_the_reported_files_for_its_item() {
    for engine in ["codex", "antigravity"] {
        for mismatch in [true, false] {
            let env = Env::initialized();
            set_config(&env, "roles.fix.engine", &format!(r#""{engine}""#));
            let (id, wt, before) = fixing_item(&env, "Scoped fix");
            append(&env, &id, "agent", hallmark::event::Body::SessionBound {});
            assert!(hall(&env).load_item(id.parse().unwrap()).unwrap().attended);
            let script = env.script(json!([{
                "role":"fixer","files":{"retry.rs":"fn retry() { lock(); deliver(); }\n"},
                "structured":{"complete":true,"files":[if mismatch {"../outside"} else {"retry.rs"}],
                    "summary":"fix: lock before delivery","fixed":["F1","F2"],"disputed":[]}
            }]));
            let step = fixer_pass(&env, &script);
            let head = git(&wt, &["rev-parse", "HEAD"]);
            if mismatch {
                assert_eq!(before, head, "{engine}: {step}");
                assert!(events(&env, &id, "fix_submitted").is_empty());
            } else {
                assert_ne!(before, head, "{engine}: {step}");
                assert_eq!(state(&env, &id), "checks", "{engine}: {step}");
                assert_eq!(
                    events(&env, &id, "commit").last().unwrap()["actor"],
                    "fixer"
                );
            }
        }
    }
}

#[test]
fn a_partial_fixer_with_no_valid_claim_leaves_edits_unstaged() {
    for (fixed, disputed) in [
        (json!(["F99"]), json!([])),
        (json!([]), json!([{"id":"F99","reason":"Already covered"}])),
        (json!([]), json!([{"id":"F2","reason":" \t "}])),
    ] {
        let env = Env::initialized();
        set_config(&env, "roles.fix.engine", r#""codex""#);
        let (id, wt, before) = fixing_item(&env, "Invalid partial fix");
        let script = env.script(json!([{
            "role":"fixer","files":{"retry.rs":"fn retry() { lock(); deliver(); }\n"},
            "structured":{"complete":false,"files":["retry.rs"],
                "summary":"Still blocked","fixed":fixed,"disputed":disputed}
        }]));
        let step = fixer_pass(&env, &script);
        assert_eq!(git(&wt, &["rev-parse", "HEAD"]), before, "{step}");
        assert!(git(&wt, &["diff", "--cached", "--name-only"]).is_empty());
        assert!(events(&env, &id, "fix_submitted").is_empty());
        assert_eq!(state(&env, &id), "fixing", "{step}");
        let failed = events(&env, &id, "run_failed");
        assert!(
            failed[0]["reason"]
                .as_str()
                .unwrap()
                .contains("Still blocked")
        );
    }
}

/// H-0176: one finding needed a CI run that only happens after the merge. The
/// fixes for the others were finished, and must not wait for it.
#[test]
fn a_fixer_stuck_on_one_finding_still_submits_the_others() {
    let edit = json!({"retry.rs":"fn retry() { lock(); deliver(); }\n"});
    for (files, fixed, disputed) in [
        (edit.clone(), json!(["F1"]), json!([])),
        (
            edit.clone(),
            json!(["F1"]),
            json!([{"id":"F2","reason":"only a run after the merge can time it"}]),
        ),
        (
            json!({}),
            json!([]),
            json!([{"id":"F2","reason":"only a run after the merge can time it"}]),
        ),
        (edit, json!([]), json!([])),
    ] {
        let env = Env::initialized();
        set_config(&env, "roles.fix.engine", r#""codex""#);
        let (id, wt, before) = fixing_item(&env, "Partial fix");
        let names: Vec<&String> = files.as_object().unwrap().keys().collect();
        let script = env.script(json!([{
            "role":"fixer","files":files,
            "structured":{"complete":false,"files":names,
                "summary":"F2 needs a hosted run","fixed":fixed,"disputed":disputed}
        }]));
        let step = fixer_pass(&env, &script);
        let head = git(&wt, &["rev-parse", "HEAD"]);
        let moved = before != head;
        assert_eq!(moved, fixed != json!([]), "{step}");
        if fixed == json!([]) && disputed == json!([]) {
            assert_eq!(state(&env, &id), "fixing", "{step}");
            let failed = events(&env, &id, "run_failed")[0].to_string();
            assert!(failed.contains("F2 needs a hosted run"), "{failed}");
        } else {
            assert_ne!(state(&env, &id), "fixing", "{step}");
            let sent = events(&env, &id, "fix_submitted");
            assert_eq!(sent.len(), 1);
            assert_eq!(sent[0]["sha"], head);
            assert_eq!(sent[0]["fixes"], fixed);
            if disputed != json!([]) {
                assert_eq!(sent[0]["disputes"], disputed);
            }
            let findings = env.hall(&env.repo, &["findings", &id, "--all"]);
            let third = &findings.json["findings"][2];
            assert_eq!(third["id"], "F3");
            assert_eq!(third["status"], "open");
            assert_eq!(
                sent[0]["fixes"].as_array().map_or(0, Vec::len),
                fixed.as_array().unwrap().len()
            );
            assert_eq!(
                sent[0]["disputes"].as_array().map_or(0, Vec::len),
                disputed.as_array().unwrap().len()
            );
        }
    }
}

/// H-0162: agy's sandbox refused `nix`, and the run said it was done. The next
/// engine takes over from its edits; without one, the run has failed.
#[cfg(unix)]
#[test]
fn an_agy_fixer_whose_gate_the_sandbox_refuses_hands_over_to_the_fallback() {
    use std::os::unix::fs::PermissionsExt;
    for fallback in [true, false] {
        let env = Env::initialized();
        set_config(&env, "roles.fix.engine", r#""antigravity""#);
        if fallback {
            set_config(&env, "roles.fix.fallback", r#"["codex:gpt-5"]"#);
        }
        let gate = "nix develop --command cargo test";
        let commands = json!([gate, "gatetool check"]).to_string();
        set_config(&env, "dev_commands", &commands);
        for (key, value) in [
            ("allow_read", "/opt/hm-read"),
            ("allow_write", "/opt/hm-write"),
            ("unix_sockets", "/opt/hm.sock"),
            ("domains", "hm.invalid"),
        ] {
            set_config(&env, &format!("sandbox.{key}"), &json!([value]).to_string());
        }
        let (id, wt, before) = fixing_item(&env, "Blocked gate");
        let stub = |name: &str, body: String| {
            let path = env.root.join(name);
            let script = format!("#!/bin/sh\n[ \"$1\" = --version ] && exit 0\n{body}");
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let report = json!({"files":["retry.rs"], "complete":true,
            "summary":"fix: lock before delivery", "fixed":["F1","F2"], "disputed":[]});
        let tool = json!({"event":"step_update","step_update":{"step_type":"tool","state":"DONE",
            "tool_info":{"name":"run_command","parameters":{"CommandLine":gate},
                "output":"zsh:1: operation not permitted: nix"}}});
        let done = json!({"event":"result","result":{"status":"SUCCESS",
            "response":"done","structured_output":report}});
        let settings = env.root.join("agy-args");
        let agy = stub(
            "agy-stub",
            format!(
                "printf '%s\\n' \"$@\" > '{}'\necho 'fn retry() {{ lock(); }}' > retry.rs\n\
                 printf '%s\\n' '{tool}' '{done}'\n",
                settings.display()
            ),
        );
        let message = json!({"type":"item.completed",
            "item":{"type":"agent_message","text":report.to_string()}});
        let codex = stub(
            "codex-stub",
            format!(
                "grep -q lock retry.rs || exit 1\n{{ printf '%s\\n' \"$@\"; cat; }} > '{}'\n\
                 printf '%s\\n' '{message}'\n",
                env.root.join("codex-prompt").display()
            ),
        );
        // A gate's program, behind a link: it is allowed, never started.
        let marker = env.root.join("gatetool-ran");
        let target = stub("gatetool-real", format!("touch '{}'\n", marker.display()));
        let target = dunce::canonicalize(target).unwrap();
        let bin = env.root.join("gate-bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::os::unix::fs::symlink(&target, bin.join("gatetool")).unwrap();
        let rest = std::env::var_os("PATH").unwrap();
        let path = std::env::join_paths([bin].into_iter().chain(std::env::split_paths(&rest)));
        let out = env
            .cmd(&env.repo)
            .env("PATH", path.unwrap())
            .env("HALL_ANTIGRAVITY", agy)
            .env("HALL_CODEX", codex)
            .env("HALL_AGY_SANDBOX", "works")
            .env("HALL_PLUGIN_DIR", env.root.join("plugin"))
            .args(["daemon", "run", "--once", "--only", "fixer"])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        let argv = std::fs::read_to_string(settings).unwrap();
        assert!(argv.contains(&format!("command({gate} *)")), "{argv}");
        assert!(argv.contains("read_file(/nix/store/*)"), "{argv}");
        for rule in [
            "read_file(/opt/hm-read/*)".to_string(),
            "write_file(/opt/hm-write/*)".into(),
            "write_file(/opt/hm.sock)".into(),
            "read_url(hm.invalid)".into(),
            format!("read_file({})", p(&target)),
        ] {
            assert!(argv.contains(&rule), "{rule} not in {argv}");
        }
        assert!(!marker.exists());
        let head = git(&wt, &["rev-parse", "HEAD"]);
        let failed = events(&env, &id, "run_failed");
        if fallback {
            assert_eq!(state(&env, &id), "checks", "{said}");
            assert_ne!(before, head);
            assert!(failed.is_empty(), "{failed:?}");
            // The fallback is told what the first engine left.
            let told = std::fs::read_to_string(env.root.join("codex-prompt")).unwrap();
            assert!(
                told.contains("uncommitted in the worktree: retry.rs"),
                "{told}"
            );
        } else {
            assert_eq!(state(&env, &id), "fixing", "{said}");
            assert_eq!(before, head);
            let reason = failed[0].to_string();
            assert!(reason.contains("operation not permitted: nix"), "{reason}");
            // The next run is told why, and finishes the edits.
            let next = json!([{"role": "fixer", "structured": report}]);
            fixer_pass(&env, &env.script(next));
            let call = env.fake_calls()[0].to_string();
            assert!(call.contains("operation not permitted: nix"), "{call}");
            assert_eq!(state(&env, &id), "checks");
        }
    }
}

#[cfg(unix)]
#[test]
fn antigravity_fixer_omits_commit_and_submit_commands_from_settings() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::initialized();
    set_config(&env, "roles.fix.engine", r#""antigravity""#);
    let (id, wt, before) = fixing_item(&env, "Antigravity fixer settings");
    let cli = env.root.join("agy-stub");
    let settings_file = env.root.join("agy-settings.json");
    let report = json!({
        "files": ["retry.rs"],
        "complete": true,
        "summary": "fix: lock before delivery",
        "fixed": ["F1", "F2"],
        "disputed": []
    });
    let response = json!({
        "event": "result",
        "result": {
            "conversation_id": "conv-fix",
            "status": "SUCCESS",
            "response": report.to_string(),
            "structured_output": report,
            "num_turns": 1,
            "usage": {"input_tokens": 100, "output_tokens": 20, "thinking_tokens": 0, "cache_read_tokens": 0}
        }
    });
    let body = format!(
        r#"#!/bin/sh
set -eu
[ "${{1:-}}" = --version ] && exit 0
case " $* " in *" --sandbox "*) ;; *) exit 1;; esac
case " $* " in *" --mode auto "*) ;; *) exit 1;; esac
case " $* " in *" --json-schema "*) ;; *) exit 1;; esac
while [ "$#" -gt 0 ]; do
  if [ "$1" = --settings ]; then printf '%s' "$2" > '{}'; break; fi
  shift
done
printf 'fn retry() {{ lock(); deliver(); }}\n' > retry.rs
printf '%s\n' '{}'
"#,
        settings_file.display(),
        response
    );
    std::fs::write(&cli, body).unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let out = env
        .cmd(&env.repo)
        .env("HALL_ANTIGRAVITY", &cli)
        .env("HALL_AGY_SANDBOX", "works")
        .env("TEST_HALL", env!("CARGO_BIN_EXE_hall"))
        .env("HALL_PLUGIN_DIR", env.root.join("plugin"))
        .args(["daemon", "run", "--once", "--only", "fixer"])
        .output()
        .unwrap();
    assert_eq!(
        state(&env, &id),
        "checks",
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert_ne!(before, git(&wt, &["rev-parse", "HEAD"]));
    let raw_settings = std::fs::read_to_string(&settings_file).unwrap();
    let settings: Value = serde_json::from_str(&raw_settings).unwrap();
    let allow: Vec<&str> = settings["permissions"]["allow"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(allow.contains(&"command(git status)"), "{allow:?}");
    assert!(allow.contains(&"command(git diff *)"), "{allow:?}");
    assert!(allow.contains(&"command(hall findings *)"), "{allow:?}");
    let deny = settings["permissions"]["deny"].as_array().unwrap();
    for forbidden in [
        "command(git add",
        "command(git commit",
        "command(hall fixed",
        "command(hall propose-ready",
    ] {
        assert!(deny.contains(&json!(format!("{forbidden} *)"))), "{deny:?}");
        assert!(
            !allow.iter().any(|rule| rule.starts_with(forbidden)),
            "{forbidden} unexpectedly allowed in {allow:?}"
        );
    }
}

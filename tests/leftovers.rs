//! ADR 0105: what a fix run leaves uncommitted goes to the next run; a
//! person's edits don't, until they release the item.

use std::path::{Path, PathBuf};

use crate::c_support::*;
use crate::common::{Env, git};
use serde_json::{Value, json};

/// Each pass is hours after the one before, past any engine limit.
fn fixer_pass(env: &Env, steps: Value) -> Value {
    let hours = 6 * env.fake_calls().len() as i64;
    let now = jiff::Timestamp::now() + jiff::SignedDuration::from_hours(hours);
    let script = env.script(steps);
    let args = ["daemon", "run", "--once", "--only", "fixer"];
    let r = env.hall_fake_at(&env.repo, &script, now, &args);
    assert_eq!(r.code, 0, "{}", r.stdout);
    r.json["steps"][0].clone()
}

fn prompt(env: &Env) -> String {
    env.fake_calls().last().unwrap().to_string()
}

/// A run that commits everything and reports the fix.
fn finishes() -> Value {
    json!([{
        "role": "fixer",
        "run": ["git add -A", "git commit -qm \"fix F1\""],
        "structured": {"summary": "s", "fixed": ["F1"], "disputed": []}
    }])
}

/// An item whose fix run left `retry.rs` half done, ending as `how` says.
fn left(env: &Env, how: Value) -> (String, PathBuf) {
    let (id, wt, _) = fixing_item(env, "Retry webhooks");
    let mut step = json!({"role": "fixer", "files": {"retry.rs": "half a fix\n"}});
    step.as_object_mut()
        .unwrap()
        .extend(how.as_object().unwrap().clone());
    fixer_pass(env, json!([step]));
    (id, wt)
}

fn finished(env: &Env, id: &str, wt: &Path) {
    let step = fixer_pass(env, finishes());
    assert_eq!(state(env, id), "checks", "{step}");
    let p = prompt(env);
    assert!(p.contains("uncommitted in the worktree: retry.rs"), "{p}");
    assert_eq!(git(wt, &["show", "HEAD:retry.rs"]).trim(), "half a fix");
    assert!(events(env, id, "held").is_empty());
}

#[test]
fn the_next_run_finishes_what_a_run_left_however_it_ended() {
    let done = json!({"structured": {"summary": "s", "fixed": ["F1"], "disputed": []}});
    for how in [
        done,
        json!({"fail": "timeout"}),
        json!({"fail": "error"}),
        json!({"fail": "rate_limit"}),
    ] {
        let env = Env::initialized();
        let (id, wt) = left(&env, how);
        finished(&env, &id, &wt);
    }
}

#[test]
fn a_report_that_says_incomplete_leaves_its_edits_to_the_next_run() {
    for engine in ["codex", "antigravity"] {
        let env = Env::initialized();
        set_config(&env, "roles.fix.engine", &format!(r#""{engine}""#));
        let report = |complete: bool| {
            json!({"complete": complete, "files": ["retry.rs"], "summary": "fix: lock",
                   "fixed": ["F1"], "disputed": []})
        };
        let (id, wt) = left(&env, json!({"structured": report(false)}));
        assert_eq!(events(&env, &id, "run_failed").len(), 1, "{engine}");
        fixer_pass(&env, json!([{"role": "fixer", "structured": report(true)}]));
        assert_eq!(state(&env, &id), "checks", "{engine}");
        assert_eq!(git(&wt, &["show", "HEAD:retry.rs"]).trim(), "half a fix");
    }
}

#[test]
fn a_persons_edits_stop_the_fixer_until_they_release_the_item() {
    let env = Env::initialized();
    let (id, wt) = left(&env, json!({"fail": "timeout"}));
    // The same file, changed since the run ended.
    std::fs::write(wt.join("retry.rs"), "by hand\n").unwrap();
    let step = fixer_pass(&env, finishes());
    let what = step["what"].as_str().unwrap();
    assert!(what.contains("held") && what.contains("retry.rs"), "{step}");
    assert_eq!(env.fake_calls().len(), 1, "no run was spent");

    let r = env.hall(&env.repo, &["retry", &id, "--reason", "go on"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    fixer_pass(&env, finishes());
    assert_eq!(state(&env, &id), "checks");
    assert_eq!(git(&wt, &["show", "HEAD:retry.rs"]).trim(), "by hand");
}

#[test]
fn a_run_hallmark_died_in_left_everything_that_is_uncommitted() {
    let env = Env::initialized();
    let (id, wt, _) = fixing_item(&env, "Retry webhooks");
    std::fs::write(wt.join("retry.rs"), "half a fix\n").unwrap();
    died(&env, &id, 1);
    finished(&env, &id, &wt);
}

#[test]
fn a_record_from_an_earlier_round_claims_nothing() {
    let env = Env::initialized();
    let (id, wt, _) = fixing_item(&env, "Retry webhooks");
    died(&env, &id, 0);
    std::fs::write(wt.join("retry.rs"), "by hand\n").unwrap();
    fixer_pass(&env, finishes());
    assert!(env.fake_calls().is_empty());
}

#[test]
fn a_new_file_from_before_the_run_is_not_the_runs() {
    let env = Env::initialized();
    let (id, wt, _) = fixing_item(&env, "Retry webhooks");
    std::fs::write(wt.join("notes.txt"), "mine\n").unwrap();
    let fails = json!([{"role": "fixer", "fail": "timeout",
                        "files": {"retry.rs": "half a fix\n", "lock.rs": "new\n"}}]);
    fixer_pass(&env, fails);
    fixer_pass(&env, finishes());
    let p = prompt(&env);
    assert!(
        p.contains("uncommitted in the worktree: lock.rs, retry.rs."),
        "{p}"
    );
    assert_eq!(state(&env, &id), "checks");
}

#[cfg(unix)]
#[test]
fn an_external_engine_is_told_what_its_failed_run_left() {
    let env = Env::initialized();
    let engine = "echo half > retry.rs && false";
    set_config(&env, "fixer", &toml(engine));
    let (id, _, _) = fixing_item(&env, "Retry webhooks");
    fixer_pass(&env, json!([]));
    fixer_pass(&env, json!([]));
    let at = format!(".git/hallmark/items/{id}/fix-r1.json");
    let brief = std::fs::read_to_string(env.repo.join(at)).unwrap();
    let brief: Value = serde_json::from_str(&brief).unwrap();
    assert_eq!(brief["left_uncommitted"], json!(["retry.rs"]));
}

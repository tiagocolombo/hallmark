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

#[cfg(unix)]
#[test]
fn a_tracked_edit_while_the_writer_waits_for_the_lock_stops_the_retry() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::initialized();
    set_config(&env, "roles.fix.engine", r#""codex""#);
    let (id, wt, _) = fixing_item(&env, "Retry webhooks");
    let stub = env.root.join("codex-stub");
    let report = json!({"complete":true,"files":["retry.rs"],"summary":"fix",
        "fixed":["F1"],"disputed":[]});
    let message = json!({"type":"item.completed",
        "item":{"type":"agent_message","text":report.to_string()}});
    std::fs::write(
        &stub,
        format!(
            r#"#!/bin/sh
[ "$1" = --version ] && exit 0
echo half > retry.rs
while [ ! -f '{}' ]; do sleep 0.02; done
echo '{message}'
"#,
            env.root.join("go").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut child = env
        .std_cmd(&env.repo)
        .env("HALL_CODEX", stub)
        .args(["daemon", "run", "--once", "--only", "fixer"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let wait = |ready: &dyn Fn() -> bool| {
        for _ in 0..500 {
            if ready() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("writer did not reach the expected step");
    };
    wait(&|| std::fs::read_to_string(wt.join("retry.rs")).unwrap() == "half\n");
    let journal = hall(&env);
    journal
        .with_repo_lock(|| {
            std::fs::write(env.root.join("go"), "")?;
            let path = journal.item_dir(id.parse().unwrap()).join("left.json");
            wait(&|| {
                std::fs::read_to_string(&path)
                    .unwrap()
                    .contains("\"running\":false")
            });
            std::fs::write(wt.join("README.md"), "by hand\n")?;
            Ok(())
        })
        .unwrap();
    assert!(child.wait().unwrap().success());
    assert!(
        events(&env, &id, "run_failed")[0]
            .to_string()
            .contains("do not match")
    );
    let step = fixer_pass(&env, finishes());
    assert!(step.to_string().contains("README.md"), "{step}");
    assert!(env.fake_calls().is_empty());
}

#[test]
fn allowing_another_round_does_not_release_a_persons_changes() {
    use hallmark::event::{Body, Event};
    let env = Env::initialized();
    let (id, wt, _) = fixing_item(&env, "Retry webhooks");
    let item = hall(&env).load_item(id.parse().unwrap()).unwrap();
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    let retry = Event::new(
        "you",
        Some(item.id),
        Body::Retried {
            reason: "go".into(),
        },
    );
    std::fs::write(wt.join("retry.rs"), "mine").unwrap();
    let sorted = hallmark::leftovers::sort(&repo, &item, &[retry]).unwrap();
    assert_eq!(sorted.theirs, ["retry.rs"]);
}

#[test]
fn a_dirty_release_does_not_cover_later_edits() {
    let env = Env::initialized();
    let (id, wt) = left(&env, json!({"fail":"timeout"}));
    std::fs::write(wt.join("retry.rs"), "released").unwrap();
    fixer_pass(&env, finishes());
    assert_eq!(
        env.hall(&env.repo, &["retry", &id, "--reason", "go"]).code,
        0
    );
    std::fs::write(wt.join("retry.rs"), "later").unwrap();
    std::fs::write(wt.join("README.md"), "also later").unwrap();
    let step = fixer_pass(&env, finishes());
    assert!(step.to_string().contains("README.md, retry.rs"), "{step}");
    assert_eq!(env.fake_calls().len(), 1);
}

#[test]
fn a_staged_edit_is_protected_even_when_the_worktree_matches() {
    let env = Env::initialized();
    let (_, wt) = left(&env, json!({"fail":"timeout"}));
    std::fs::write(wt.join("retry.rs"), "mine").unwrap();
    git(&wt, &["add", "retry.rs"]);
    std::fs::write(wt.join("retry.rs"), "half a fix\n").unwrap();
    fixer_pass(&env, finishes());
    assert_eq!(env.fake_calls().len(), 1);
    assert_eq!(git(&wt, &["show", ":retry.rs"]), "mine");
}

#[cfg(unix)]
#[test]
fn a_redirected_symlink_is_not_the_runs_even_with_identical_targets() {
    let env = Env::initialized();
    let (_, wt, _) = fixing_item(&env, "Retry webhooks");
    for name in ["one", "two"] {
        std::fs::write(env.root.join(name), "same").unwrap();
    }
    fixer_pass(
        &env,
        json!([{"role":"fixer","fail":"timeout",
        "run":[format!("ln -sf '{}' retry.rs", env.root.join("one").display())]}]),
    );
    let link = wt.join("retry.rs");
    assert!(link.is_symlink());
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(env.root.join("two"), link).unwrap();
    fixer_pass(&env, finishes());
    assert_eq!(env.fake_calls().len(), 1);
}

#[test]
fn a_completed_record_from_an_earlier_round_claims_nothing() {
    let env = Env::initialized();
    let (id, _) = left(&env, json!({"fail":"timeout"}));
    let path = hall(&env).item_dir(id.parse().unwrap()).join("left.json");
    let mut record: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(record["left"]["retry.rs"] != Value::Null);
    record["round"] = json!(0);
    std::fs::write(path, record.to_string()).unwrap();
    fixer_pass(&env, finishes());
    assert_eq!(env.fake_calls().len(), 1);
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

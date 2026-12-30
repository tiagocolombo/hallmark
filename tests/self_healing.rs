//! Self-healing workers and engine failover (H-0174, ADR 0113).
//! Covers all seven acceptance criteria without spending any model usage.

use std::path::{Path, PathBuf};

use hallmark::event::{Body, Event};
use hallmark::item::{HoldKind, ItemId};
use hallmark::recovery::{
    AUTO_RELEASE_COOLDOWNS_SECS, MAX_AUTO_RELEASES, WorktreeStatus, auto_release_holds_at,
    ensure_worktree, hall_version,
};
use hallmark::repo::Repo;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use crate::c_support::*;
use crate::common::{Env, commit_file, git};

fn run_worker_at(env: &Env, worker: &str, script: &Path, now: Timestamp) -> Value {
    let r = env.hall_fake_at(
        &env.repo,
        script,
        now,
        &["daemon", "run", "--once", "--only", worker],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    r.json["steps"][0].clone()
}

fn builder_env() -> Env {
    let env = Env::initialized();
    set_config(&env, "builder", "true");
    env
}

fn ready_for_builder_at() -> Timestamp {
    Timestamp::now() + SignedDuration::from_mins(5)
}

fn reopened_delivery_item(env: &Env, title: &str, pr_url: &str) -> (String, PathBuf, String) {
    let (id, wt, sha) = hallmarked_item(env, title);
    append(
        env,
        &id,
        "shipper",
        Body::Shipped {
            sha: sha.clone(),
            pr_url: Some(pr_url.into()),
        },
    );
    append(
        env,
        &id,
        "delivery",
        Body::Reopened {
            pr_url: pr_url.into(),
            pr_head: sha.clone(),
            base: "main".into(),
            worktree: wt.to_string_lossy().into_owned(),
        },
    );
    assert_eq!(state(env, &id), "development");
    (id, wt, sha)
}

// --- Criterion 1: Delivery interrupted-run recovery + journal diff archiving --

#[cfg(unix)]
#[test]
fn delivery_finishes_an_interrupted_rebase_and_archives_its_diff() {
    let env = Env::initialized();
    let (id, wt, _) =
        reopened_delivery_item(&env, "Retry webhooks", "https://github.com/acme/app/pull/1");
    // Advance main with a conflicting change and request a rebase.
    commit_file(&env.repo, "retry.rs", "fn retry() { main_side(); }\n");
    append(
        &env,
        &id,
        "delivery",
        Body::RebaseRequested {
            onto: "main".into(),
            reason: "conflicts with main".into(),
            files: vec!["retry.rs".into()],
        },
    );

    // Simulate a prior interrupted delivery run leaving a rebase in progress
    // (conflict in retry.rs) with no human edits afterward.
    let status = std::process::Command::new("git")
        .current_dir(&wt)
        .args(["rebase", "main"])
        .output()
        .unwrap();
    assert!(!status.status.success(), "expected rebase conflict");
    assert!(hallmark::git::rebase_in_progress(&wt));
    let round = hall(&env).load_item(id.parse().unwrap()).unwrap().round;
    died(&env, &id, round);

    // The next tick archives a diff in the item journal and finishes the
    // rebase instead of holding.
    let resolve = env.script(json!([{
        "role": "fixer",
        "files": {"retry.rs": "fn retry() { both(); }\n"},
        "run": ["git add retry.rs", "GIT_EDITOR=true git rebase --continue"],
        "result": "resolved"
    }]));
    let step = run_worker_at(&env, "delivery", &resolve, Timestamp::now());
    assert!(
        step["what"].as_str().unwrap().contains("sent to review"),
        "{step}"
    );
    assert_eq!(state(&env, &id), "checks");
    assert!(events(&env, &id, "held").is_empty());

    let recovered = events(&env, &id, "worktree_recovered");
    assert!(
        recovered.iter().any(|e| e["action"] == "delivery_rebase"),
        "{recovered:?}"
    );
    let diff_rel = recovered
        .iter()
        .find(|e| e["action"] == "delivery_rebase")
        .unwrap()["diff"]
        .as_str()
        .expect("diff path archived in journal");
    let diff_path = hall(&env).item_dir(id.parse().unwrap()).join(diff_rel);
    assert!(
        diff_path.is_file(),
        "missing archived diff {}",
        diff_path.display()
    );
    let diff_body = std::fs::read_to_string(&diff_path).unwrap();
    assert!(diff_body.contains("rebase in progress"), "{diff_body}");
}

/// Hallmark died while a run resolved conflicts, and a person resolved them
/// before it came back. Nothing tells the two apart, so nothing is undone.
#[cfg(unix)]
#[test]
fn an_interrupted_rebase_keeps_what_a_person_resolved_since() {
    for finishes in [true, false] {
        let env = Env::initialized();
        let (id, wt, _) =
            reopened_delivery_item(&env, "Retry webhooks", "https://github.com/acme/app/pull/1");
        commit_file(&env.repo, "retry.rs", "fn retry() { main_side(); }\n");
        append(
            &env,
            &id,
            "delivery",
            Body::RebaseRequested {
                onto: "main".into(),
                reason: "conflicts with main".into(),
                files: vec!["retry.rs".into()],
            },
        );
        let _ = std::process::Command::new("git")
            .current_dir(&wt)
            .args(["rebase", "main"])
            .output()
            .unwrap();
        let round = hall(&env).load_item(id.parse().unwrap()).unwrap().round;
        died(&env, &id, round);
        let theirs = "fn retry() { by_hand(); }\n";
        std::fs::write(wt.join("retry.rs"), theirs).unwrap();
        git(&wt, &["add", "retry.rs"]);

        let script = env.script(if finishes {
            json!([{"role": "fixer", "run": ["GIT_EDITOR=true git rebase --continue"],
                    "result": "finished"}])
        } else {
            json!([{"role": "fixer", "fail": "timeout"}, {"role": "fixer", "result": "stuck"}])
        });
        let step = run_worker_at(&env, "delivery", &script, Timestamp::now());
        let told = env.fake_calls()[0]["prompt"].to_string();
        assert!(told.contains("Keep what is already resolved"), "{told}");
        if finishes {
            assert_eq!(state(&env, &id), "checks", "{step}");
            assert_eq!(git(&wt, &["show", "HEAD:retry.rs"]).trim(), theirs.trim());
            continue;
        }
        // Failed runs leave it too, and the second one asks the person.
        for held in [0, 1] {
            assert_eq!(env.fake_calls().len(), held + 1, "each tick ran an engine");
            assert_eq!(events(&env, &id, "held").len(), held);
            assert!(hallmark::git::rebase_in_progress(&wt));
            assert_eq!(
                std::fs::read_to_string(wt.join("retry.rs")).unwrap(),
                theirs
            );
            if held == 0 {
                run_worker_at(&env, "delivery", &script, Timestamp::now());
            }
        }
    }
}

/// After a resumed run that couldn't finish, the rebase is still Hallmark's,
/// until someone changes a file.
#[cfg(unix)]
#[test]
fn a_resumed_rebase_stays_ours_until_a_person_changes_it() {
    for touched in [false, true] {
        let env = Env::initialized();
        let (id, wt, _) =
            reopened_delivery_item(&env, "Retry webhooks", "https://github.com/acme/app/pull/1");
        commit_file(&env.repo, "retry.rs", "fn retry() { main_side(); }\n");
        append(
            &env,
            &id,
            "delivery",
            Body::RebaseRequested {
                onto: "main".into(),
                reason: "conflicts with main".into(),
                files: vec!["retry.rs".into()],
            },
        );
        let _ = std::process::Command::new("git")
            .current_dir(&wt)
            .args(["rebase", "main"])
            .output()
            .unwrap();
        let round = hall(&env).load_item(id.parse().unwrap()).unwrap().round;
        died(&env, &id, round);
        let limited = env.script(json!([{"role": "fixer", "fail": "rate_limit"}]));
        let step = run_worker_at(&env, "delivery", &limited, Timestamp::now());
        assert_eq!(step["progress"], "pause", "{step}");
        assert!(hallmark::git::rebase_in_progress(&wt));

        if touched {
            // Not the file in conflict, which is still as the run left it.
            std::fs::write(wt.join("README.md"), "by hand\n").unwrap();
        }
        let script = env.script(json!([{
            "role": "fixer",
            "files": {"retry.rs": "fn retry() { both(); }\n"},
            "run": ["git add retry.rs", "GIT_EDITOR=true git rebase --continue"],
            "result": "resolved"
        }]));
        let later = Timestamp::now() + SignedDuration::from_hours(2);
        run_worker_at(&env, "delivery", &script, later);
        assert_eq!(events(&env, &id, "held").len(), usize::from(touched));
        assert_eq!(hallmark::git::rebase_in_progress(&wt), touched);
        assert_eq!(env.fake_calls().len(), 1 + usize::from(!touched));
        if touched {
            let kept = std::fs::read_to_string(wt.join("README.md")).unwrap();
            assert_eq!(kept, "by hand\n");
        } else {
            assert_eq!(state(&env, &id), "checks");
        }
    }
}

/// While the dev run's engine rests, git still rebases what it can alone. A
/// rebase that conflicts is undone, and isn't tried again until there is one.
#[cfg(unix)]
#[test]
fn a_rebase_without_an_engine_is_finished_or_undone_and_waits() {
    for conflicts in [false, true] {
        let env = Env::initialized();
        let (id, wt, sha) =
            reopened_delivery_item(&env, "Retry webhooks", "https://github.com/acme/app/pull/1");
        let file = if conflicts { "retry.rs" } else { "other.rs" };
        commit_file(&env.repo, file, "fn main_side() {}\n");
        append(
            &env,
            &id,
            "delivery",
            Body::RebaseRequested {
                onto: "main".into(),
                reason: "behind main".into(),
                files: vec![],
            },
        );
        let limits = hall(&env).root.join("engine-limits.json");
        let until = Timestamp::now() + SignedDuration::from_mins(60);
        let resting = json!({"limits": {}, "last": {}, "backoffs":
            {"claude": {"failures": 4, "until": until}}});
        std::fs::write(&limits, resting.to_string()).unwrap();
        let script = env.script(json!([{
            "role": "fixer",
            "files": {"retry.rs": "fn retry() { both(); }\n"},
            "run": ["git add retry.rs", "GIT_EDITOR=true git rebase --continue"],
            "result": "resolved"
        }]));
        let live = || std::fs::read_to_string(hall(&env).live_log()).unwrap();
        for _ in 0..3 {
            let step = run_worker_at(&env, "delivery", &script, Timestamp::now());
            if conflicts {
                assert_eq!(step["progress"], "idle", "{step}");
            }
            assert!(!hallmark::git::rebase_in_progress(&wt));
        }
        assert!(events(&env, &id, "held").is_empty());
        assert!(env.fake_calls().is_empty());
        assert_eq!(live().matches("delivery: rebasing").count(), 1);
        if conflicts {
            assert_eq!(git(&wt, &["rev-parse", "HEAD"]), sha);
            assert_eq!(state(&env, &id), "development");
            std::fs::remove_file(&limits).unwrap();
            run_worker_at(&env, "delivery", &script, Timestamp::now());
            assert_eq!(env.fake_calls().len(), 1);
        }
        assert_eq!(state(&env, &id), "checks");
    }
}

/// The base can move while Hallmark is down: the old rebase is finished, and
/// the next tick starts one onto the new base.
#[cfg(unix)]
#[test]
fn an_interrupted_rebase_onto_an_older_base_is_followed_by_another() {
    let env = Env::initialized();
    let (id, wt, _) =
        reopened_delivery_item(&env, "Retry webhooks", "https://github.com/acme/app/pull/1");
    commit_file(&env.repo, "retry.rs", "fn retry() { main_side(); }\n");
    append(
        &env,
        &id,
        "delivery",
        Body::RebaseRequested {
            onto: "main".into(),
            reason: "conflicts with main".into(),
            files: vec!["retry.rs".into()],
        },
    );
    let _ = std::process::Command::new("git")
        .current_dir(&wt)
        .args(["rebase", "main"])
        .output()
        .unwrap();
    let round = hall(&env).load_item(id.parse().unwrap()).unwrap().round;
    died(&env, &id, round);
    commit_file(&env.repo, "later.rs", "fn later() {}\n");

    let script = env.script(json!([{
        "role": "fixer",
        "files": {"retry.rs": "fn retry() { both(); }\n"},
        "run": ["git add retry.rs", "GIT_EDITOR=true git rebase --continue"],
        "result": "resolved"
    }]));
    let step = run_worker_at(&env, "delivery", &script, Timestamp::now());
    let what = step["what"].as_str().unwrap();
    assert!(what.contains("interrupted rebase finished"), "{step}");
    assert!(events(&env, &id, "run_failed").is_empty());
    run_worker_at(&env, "delivery", &script, Timestamp::now());
    assert_eq!(env.fake_calls().len(), 1, "the second one has no conflict");
    assert_eq!(state(&env, &id), "checks");
    assert!(wt.join("later.rs").is_file());
}

#[cfg(unix)]
#[test]
fn delivery_feedback_and_ci_fix_interrupted_runs_archive_diff_and_retry() {
    for mode in ["feedback", "ci_fix"] {
        let env = Env::initialized();
        let (id, _wt, _sha) =
            reopened_delivery_item(&env, "Retry webhooks", "https://github.com/acme/app/pull/2");
        if mode == "feedback" {
            append(
                &env,
                &id,
                "delivery",
                Body::FeedbackRequested {
                    pr_url: "https://github.com/acme/app/pull/2".into(),
                    comments: vec![hallmark::event::PrComment {
                        author: "ana".into(),
                        body: "Please add retries.".into(),
                        path: Some("retry.rs".into()),
                        line: Some(1),
                        at: Timestamp::now(),
                    }],
                    until: Timestamp::now(),
                },
            );
        } else {
            append(
                &env,
                &id,
                "delivery",
                Body::CiFixRequested {
                    pr_url: "https://github.com/acme/app/pull/2".into(),
                    failing: vec![hallmark::event::FailingCheck {
                        name: "cargo test".into(),
                        link: None,
                    }],
                },
            );
        }

        // First run writes tracked + untracked edits and times out.
        let s1 = env.script(json!([{
            "role": "fixer",
            "files": {
                "retry.rs": "fn retry() { partial(); }\n",
                "scratch.txt": "wip note\n"
            },
            "fail": "timeout"
        }]));
        run_worker_at(&env, "delivery", &s1, Timestamp::now());
        assert!(events(&env, &id, "held").is_empty(), "{mode}");

        // While no engine can run, the ticks archive the edits once.
        let limits = hall(&env).root.join("engine-limits.json");
        let until = Timestamp::now() + SignedDuration::from_hours(3);
        let limited = json!({"limits": {"claude": until}, "last": {}});
        std::fs::write(&limits, limited.to_string()).unwrap();
        for _ in 0..3 {
            run_worker_at(&env, "delivery", &s1, Timestamp::now());
        }
        assert_eq!(events(&env, &id, "worktree_recovered").len(), 1, "{mode}");
        let dir = hall(&env).item_recovery(id.parse().unwrap());
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1, "{mode}");
        assert_eq!(env.fake_calls().len(), 1, "{mode}");
        std::fs::remove_file(&limits).unwrap();

        // Second run finishes and commits without holding; diff is archived first.
        let s2 = env.script(json!([{
            "role": "fixer",
            "run": ["rm -f scratch.txt", "git add retry.rs", "git commit -qm \"finish\""],
            "result": "finished"
        }]));
        let step = run_worker_at(
            &env,
            "delivery",
            &s2,
            Timestamp::now() + SignedDuration::from_mins(10),
        );
        assert!(
            step["what"].as_str().unwrap().contains("sent to review"),
            "{mode}: {step}"
        );
        assert_eq!(state(&env, &id), "checks", "{mode}");
        assert!(events(&env, &id, "held").is_empty(), "{mode}");

        let recovered = events(&env, &id, "worktree_recovered");
        let rec = recovered
            .iter()
            .find(|e| e["action"] == "delivery_leftovers")
            .unwrap_or_else(|| panic!("{mode}: expected delivery_leftovers in {recovered:?}"));
        let diff_rel = rec["diff"].as_str().unwrap();
        let diff_body =
            std::fs::read_to_string(hall(&env).item_dir(id.parse().unwrap()).join(diff_rel))
                .unwrap();
        assert!(diff_body.contains("partial();"), "{mode}: {diff_body}");
        assert!(
            diff_body.contains("scratch.txt (9 bytes)"),
            "{mode}: {diff_body}"
        );
        assert!(!diff_body.contains("wip note"), "{mode}: {diff_body}");
    }
}

#[cfg(unix)]
#[test]
fn delivery_never_discards_human_edits_or_manual_rebase() {
    // 1. Human manually starts a rebase with no interrupted delivery run.
    let env = Env::initialized();
    let (id, wt, _) =
        reopened_delivery_item(&env, "Retry webhooks", "https://github.com/acme/app/pull/3");
    commit_file(&env.repo, "retry.rs", "fn retry() { main_side(); }\n");
    append(
        &env,
        &id,
        "delivery",
        Body::RebaseRequested {
            onto: "main".into(),
            reason: "conflicts".into(),
            files: vec!["retry.rs".into()],
        },
    );
    let _ = std::process::Command::new("git")
        .current_dir(&wt)
        .args(["rebase", "main"])
        .output()
        .unwrap();
    assert!(hallmark::git::rebase_in_progress(&wt));

    let empty = env.script(json!([]));
    let step = run_worker_at(&env, "delivery", &empty, Timestamp::now());
    assert!(step["what"].as_str().unwrap().contains("held"), "{step}");
    assert!(
        hallmark::git::rebase_in_progress(&wt),
        "human rebase must never be aborted"
    );
    assert!(env.fake_calls().is_empty());

    // 2. Human modifies a file after an interrupted delivery run ended.
    let env2 = Env::initialized();
    let (id2, wt2, _) = reopened_delivery_item(
        &env2,
        "Retry webhooks",
        "https://github.com/acme/app/pull/4",
    );
    append(
        &env2,
        &id2,
        "delivery",
        Body::FeedbackRequested {
            pr_url: "https://github.com/acme/app/pull/4".into(),
            comments: vec![hallmark::event::PrComment {
                author: "ana".into(),
                body: "Fix it.".into(),
                path: None,
                line: None,
                at: Timestamp::now(),
            }],
            until: Timestamp::now(),
        },
    );
    let s1 = env2.script(json!([{
        "role": "fixer",
        "files": {"retry.rs": "fn retry() { agent(); }\n"},
        "fail": "timeout"
    }]));
    run_worker_at(&env2, "delivery", &s1, Timestamp::now());
    std::fs::write(wt2.join("retry.rs"), "fn retry() { human_edit(); }\n").unwrap();

    let s2 = env2.script(json!([]));
    let step2 = run_worker_at(
        &env2,
        "delivery",
        &s2,
        Timestamp::now() + SignedDuration::from_mins(10),
    );
    assert!(step2["what"].as_str().unwrap().contains("held"), "{step2}");
    assert_eq!(
        std::fs::read_to_string(wt2.join("retry.rs")).unwrap(),
        "fn retry() { human_edit(); }\n"
    );
    assert_eq!(
        env2.fake_calls().len(),
        1,
        "no model run spent on human edits"
    );
}

// --- Criterion 2 & 3: Failover keeps edits, per-engine backoff, 0 item failures --

#[test]
fn the_builder_fails_over_with_its_edits_and_zero_item_failures() {
    let env = builder_env();
    set_config(&env, "engines.fallback", r#"["codex:gpt-5"]"#);
    let (id, wt) = env.new_item("Self-healing builder");

    let script = env.script(json!([
        {
            "role": "builder",
            "files": {
                "README.md": "half an edit\n",
                "started.rs": "half written\n"
            },
            "run": ["git add README.md"],
            "fail": "permission_denied"
        },
        {
            "role": "builder",
            "files": {"built.rs": "fn built() {}\n"},
            "structured": {
                "complete": true,
                "files": ["README.md", "built.rs", "started.rs"],
                "summary": "feat: build it",
                "tested": "unit tested",
                "ask": false
            }
        }
    ]));

    let t0 = ready_for_builder_at();
    let step = run_worker_at(&env, "builder", &script, t0);
    assert!(step["what"].as_str().unwrap().contains("built"), "{step}");
    // 0 item run failures recorded when primary hit permission denied and fallback succeeded.
    assert!(events(&env, &id, "run_failed").is_empty());
    assert!(events(&env, &id, "held").is_empty());
    // The fallback was told what the first engine left, although it had
    // staged some of it, and finished it.
    let told = env.fake_calls()[1]["prompt"].to_string();
    assert!(told.contains("README.md, started.rs"), "{told}");
    assert!(git(&wt, &["status", "--porcelain"]).trim().is_empty());
    assert_eq!(git(&wt, &["show", "HEAD:README.md"]).trim(), "half an edit");
    assert_eq!(
        git(&wt, &["show", "HEAD:started.rs"]).trim(),
        "half written"
    );
    assert_eq!(git(&wt, &["show", "HEAD:built.rs"]).trim(), "fn built() {}");
    // Primary engine was placed on per-engine backoff: next item immediately
    // skips primary without spawning its CLI and goes straight to codex.
    let (id2, _wt2) = env.new_item("Second item during primary backoff");
    let script2 = env.script(json!([{
        "role": "builder",
        "files": {"two.rs": "fn two() {}\n"},
        "structured": {
            "complete": true,
            "files": ["two.rs"],
            "summary": "feat: second built",
            "tested": "unit tested",
            "ask": false
        }
    }]));
    let step2 = run_worker_at(
        &env,
        "builder",
        &script2,
        t0 + SignedDuration::from_secs(60),
    );
    assert!(step2["what"].as_str().unwrap().contains("built"), "{step2}");
    let calls = env.fake_calls();
    // 2 calls on first item (claude -> codex), then ONLY 1 call on second item (codex directly!).
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert_eq!(calls[2]["engine"], "codex");
    assert!(events(&env, &id2, "run_failed").is_empty());
}

#[test]
fn the_fixer_fails_over_and_keeps_what_is_in_the_worktree() {
    let env = Env::initialized();
    set_config(&env, "engines.fallback", r#"["codex:gpt-5"]"#);
    let (id, wt, _) = fixing_item(&env, "Retry webhooks");
    // A person's note, there before the run.
    std::fs::write(wt.join("human-notes.txt"), "keep me\n").unwrap();

    let script = env.script(json!([
        {
            "role": "fixer",
            "files": {
                "retry.rs": "fn retry() { broken_partial(); }\n",
                "helper.rs": "fn helper() {}\n"
            },
            "fail": "sandbox_blocked"
        },
        {
            "role": "fixer",
            "files": {"retry.rs": "fn retry() { clean_fix(); }\n"},
            "structured": {
                "complete": true,
                "files": ["helper.rs", "human-notes.txt", "retry.rs"],
                "summary": "fix F1 cleanly",
                "fixed": ["F1"],
                "disputed": []
            }
        }
    ]));
    let step = run_worker_at(&env, "fixer", &script, Timestamp::now());
    assert!(
        step["what"].as_str().unwrap().contains("resubmitted"),
        "{step}"
    );
    assert_eq!(state(&env, &id), "checks");
    assert!(events(&env, &id, "run_failed").is_empty());
    assert_eq!(
        git(&wt, &["show", "HEAD:retry.rs"]).trim(),
        "fn retry() { clean_fix(); }"
    );
    assert_eq!(
        std::fs::read_to_string(wt.join("human-notes.txt")).unwrap(),
        "keep me\n"
    );
    assert_eq!(
        git(&wt, &["show", "HEAD:helper.rs"]).trim(),
        "fn helper() {}"
    );
    // Only the first engine's files are the fallback's to finish.
    let told = env.fake_calls()[1]["prompt"].to_string();
    assert!(
        told.contains("uncommitted in the worktree: helper.rs, retry.rs."),
        "{told}"
    );
}

#[cfg(unix)]
#[test]
fn delivery_fails_over_and_keeps_the_edits() {
    let env = Env::initialized();
    set_config(&env, "engines.fallback", r#"["codex:gpt-5"]"#);
    let (id, wt, _) = reopened_delivery_item(
        &env,
        "Delivery failover",
        "https://github.com/acme/app/pull/11",
    );
    append(
        &env,
        &id,
        "delivery",
        Body::FeedbackRequested {
            pr_url: "https://github.com/acme/app/pull/11".into(),
            comments: vec![hallmark::event::PrComment {
                author: "ana".into(),
                body: "Add timeout.".into(),
                path: Some("retry.rs".into()),
                line: Some(1),
                at: Timestamp::now(),
            }],
            until: Timestamp::now(),
        },
    );

    let script = env.script(json!([
        {
            "role": "fixer",
            "files": {
                "retry.rs": "fn retry() { half_baked(); }\n",
                "backoff.rs": "fn backoff() {}\n"
            },
            "fail": "permission_denied"
        },
        {
            "role": "fixer",
            "run": [
                "grep -q half_baked retry.rs && echo 'fn retry() { with_timeout(); }' > retry.rs && git add retry.rs backoff.rs && git commit -qm \"Add timeout\""
            ],
            "result": "addressed"
        }
    ]));
    let step = run_worker_at(&env, "delivery", &script, Timestamp::now());
    assert!(
        step["what"].as_str().unwrap().contains("sent to review"),
        "{step}"
    );
    assert_eq!(state(&env, &id), "checks");
    assert!(events(&env, &id, "run_failed").is_empty());
    assert_eq!(
        git(&wt, &["show", "HEAD:backoff.rs"]).trim(),
        "fn backoff() {}"
    );
    assert_eq!(
        git(&wt, &["show", "HEAD:retry.rs"]).trim(),
        "fn retry() { with_timeout(); }"
    );
}

#[test]
fn failover_preserves_commits_when_head_advanced_before_abort() {
    let env = builder_env();
    set_config(&env, "engines.fallback", r#"["codex:gpt-5"]"#);
    let (id, wt) = env.new_item("Commit then abort");
    let before_head = git(&wt, &["rev-parse", "HEAD"]);

    let script = env.script(json!([
        {
            "role": "builder",
            "files": {"step1.rs": "fn step1() {}\n"},
            "run": ["git add step1.rs", "git commit -qm \"wip: step 1\""],
            "fail": "permission_denied"
        },
        {
            "role": "builder",
            "files": {"step2.rs": "fn step2() {}\n"},
            "structured": {
                "complete": true,
                "files": ["step2.rs"],
                "summary": "feat: both steps preserved",
                "tested": "step1 commit preserved on HEAD",
                "ask": false
            }
        }
    ]));
    let step = run_worker_at(&env, "builder", &script, ready_for_builder_at());
    assert!(step["what"].as_str().unwrap().contains("built"), "{step}");
    let after_head = git(&wt, &["rev-parse", "HEAD"]);
    assert_ne!(before_head, after_head);
    assert_eq!(git(&wt, &["show", "HEAD:step1.rs"]).trim(), "fn step1() {}");
    assert_eq!(git(&wt, &["show", "HEAD:step2.rs"]).trim(), "fn step2() {}");
    assert!(events(&env, &id, "run_failed").is_empty());
}

#[test]
fn cli_adapter_failures_back_off_and_succeed_without_item_failures() {
    use hallmark::runner::{Failure, Metered, RunOutcome, RunRequest, Runner, run_metered};

    struct Adapter;
    impl Runner for Adapter {
        fn run(&self, req: &RunRequest) -> RunOutcome {
            let engine = req.engine.as_deref().unwrap();
            let failure = match engine {
                "gemini" | "opencode" => {
                    return hallmark::engine::cli_adapters::parse_generic_output(
                        req,
                        "",
                        "permission denied",
                        Some(1),
                        10,
                        engine,
                        hallmark::config::CustomOutputMode::Text,
                    );
                }
                "codex" => Some(Failure::Error {
                    message: "codex exec failed: harness initialization failed".into(),
                }),
                "antigravity" => None,
                _ => panic!("unexpected engine {engine}"),
            };
            RunOutcome {
                result: None,
                raw: String::new(),
                stderr: String::new(),
                exit_code: Some(i32::from(failure.is_some())),
                duration_ms: 10,
                failure,
                left_running: None,
            }
        }
    }

    let env = Env::initialized();
    let (id, wt) = env.new_item("CLI failover");
    let repo = Repo::discover(&env.repo).unwrap();
    let req = RunRequest {
        role: "reviewer".into(),
        room: "assay".into(),
        engine: Some("gemini".into()),
        fallbacks: vec![
            "opencode:model".into(),
            "codex:gpt-5".into(),
            "antigravity:model".into(),
        ],
        read_only: true,
        cwd: wt,
        ..Default::default()
    };
    let result = run_metered(&repo, &Adapter, Some(id.parse().unwrap()), &req).unwrap();
    assert!(matches!(result, Metered::Done(_)));
    assert!(events(&env, &id, "run_failed").is_empty());
    let limits = repo.hall.root.join("engine-limits.json");
    let state: Value = serde_json::from_slice(&std::fs::read(limits).unwrap()).unwrap();
    for engine in ["gemini", "opencode", "codex"] {
        assert_eq!(state["backoffs"][engine]["failures"], 1, "{state}");
    }
}

#[test]
fn engine_backoff_skips_cli_until_cooldown_and_only_counts_failure_when_none_cooling() {
    // Alone, and with a second model on the same broken engine.
    for second_model in [false, true] {
        engine_backoff(second_model);
    }
}

fn engine_backoff(second_model: bool) {
    let env = Env::initialized();
    if second_model {
        set_config(&env, "roles.fix.fallback", r#"["haiku"]"#);
    }
    let (id, _wt, _) = fixing_item(&env, "No fallback item");
    let t0 = Timestamp::now();

    // Tick 1: lone primary fails with permission_denied -> no engine is cooling,
    // so 1 item run_failed is recorded and primary is placed on 5m backoff.
    let s1 = env.script(json!([{"role": "fixer", "fail": "permission_denied"}]));
    run_worker_at(&env, "fixer", &s1, t0);
    assert_eq!(events(&env, &id, "run_failed").len(), 1);
    assert_eq!(env.fake_calls().len(), 1);

    // Tick 2 at t0 + 120s (< 300s backoff): primary is skipped WITHOUT spawning
    // its CLI and without incrementing item run_failed count!
    let s2 = env.script(json!([{"role": "fixer", "fail": "permission_denied"}]));
    let step2 = run_worker_at(&env, "fixer", &s2, t0 + SignedDuration::from_secs(120));
    assert_eq!(step2["progress"], "idle", "{step2}");
    assert_eq!(
        env.fake_calls().len(),
        1,
        "engine in backoff must not spawn CLI"
    );
    assert_eq!(events(&env, &id, "run_failed").len(), 1);

    // Tick 3 at t0 + 300s (backoff expired): primary runs again, fails -> 2nd
    // failure holds the item as a RECOVERABLE hold.
    run_worker_at(&env, "fixer", &s2, t0 + SignedDuration::from_secs(300));
    assert_eq!(env.fake_calls().len(), 2);
    assert_eq!(events(&env, &id, "run_failed").len(), 2);
    let held = events(&env, &id, "held");
    assert_eq!(held.len(), 1);
    assert_eq!(held[0]["recoverable"], json!(true));
    assert_eq!(held[0]["role"], "fixer");
}

// --- Criterion 4 & 7: Recoverable vs human holds, auto-release triggers, cap --

#[test]
fn recoverable_hold_auto_releases_at_exact_cooldown_and_stops_at_retry_cap() {
    let env = Env::initialized();
    let (id, _wt, _) = fixing_item(&env, "Recoverable hold backoff");
    let item_id: ItemId = id.parse().unwrap();
    let repo = Repo::discover(&env.repo).unwrap();

    let mut now = Timestamp::now();
    for attempt in 0..MAX_AUTO_RELEASES {
        let cooldown = AUTO_RELEASE_COOLDOWNS_SECS[attempt as usize];
        let mut hold_ev = Event::new(
            "fixer",
            Some(item_id),
            Body::held_recoverable(
                HoldKind::RunFailed,
                "the fixer run failed twice: agy permission denied".into(),
                "fixer",
                vec![],
            ),
        );
        hold_ev.t = now;
        repo.hall.append_item(item_id, &hold_ev).unwrap();
        repo.hall.refresh_item_json(item_id).unwrap();

        // elapsed < cooldown -> stays held (0 releases, 0 model runs).
        let before = now + SignedDuration::from_secs(cooldown - 1);
        assert!(
            auto_release_holds_at(&repo, before, hall_version())
                .unwrap()
                .is_empty(),
            "attempt {attempt}: must stay held at elapsed={}",
            cooldown - 1
        );
        assert!(repo.hall.load_item(item_id).unwrap().hold.is_some());

        // elapsed >= cooldown -> releases!
        let at_edge = now + SignedDuration::from_secs(cooldown);
        let released = auto_release_holds_at(&repo, at_edge, hall_version()).unwrap();
        assert_eq!(released, vec![id.clone()], "attempt {attempt}");
        assert!(repo.hall.load_item(item_id).unwrap().hold.is_none());
        now = at_edge + SignedDuration::from_secs(10);
    }

    // After MAX_AUTO_RELEASES consecutive auto-releases, the next recoverable
    // hold MUST NOT auto-release even after a full day, new fallback, or newer version!
    let mut capped_ev = Event::new(
        "fixer",
        Some(item_id),
        Body::held_recoverable(
            HoldKind::RunFailed,
            "the fixer run failed twice: persistent error".into(),
            "fixer",
            vec![],
        ),
    );
    capped_ev.t = now;
    repo.hall.append_item(item_id, &capped_ev).unwrap();
    repo.hall.refresh_item_json(item_id).unwrap();

    let far_future = now + SignedDuration::from_hours(48);
    assert!(
        auto_release_holds_at(&repo, far_future, "99.0.0")
            .unwrap()
            .is_empty(),
        "must stop auto-releasing after bounded retry cap"
    );
    assert!(repo.hall.load_item(item_id).unwrap().hold.is_some());
    assert!(env.fake_calls().is_empty(), "zero model runs spent");
}

#[test]
fn recoverable_hold_auto_releases_when_fallback_becomes_available_or_hall_upgrades() {
    // 1. Configured fallback becomes available before cooldown elapses.
    let env = Env::initialized();
    let (id, _wt, _) = fixing_item(&env, "Fallback arrives");
    let item_id: ItemId = id.parse().unwrap();
    let t0 = Timestamp::now();
    let mut ev1 = Event::new(
        "fixer",
        Some(item_id),
        Body::held_recoverable(
            HoldKind::RunFailed,
            "the fixer run failed twice: agy permission denied".into(),
            "fixer",
            vec![],
        ),
    );
    ev1.t = t0;
    hall(&env).append_item(item_id, &ev1).unwrap();
    hall(&env).refresh_item_json(item_id).unwrap();

    let soon = t0 + SignedDuration::from_secs(5);
    let repo_before = Repo::discover(&env.repo).unwrap();
    assert!(
        auto_release_holds_at(&repo_before, soon, hall_version())
            .unwrap()
            .is_empty(),
        "no fallback yet and elapsed < cooldown"
    );

    // Operator configures a fallback engine: watchman immediately auto-releases.
    set_config(&env, "engines.fallback", r#"["codex:gpt-5"]"#);
    let empty = env.script(json!([]));
    let step = run_worker_at(&env, "watchman", &empty, soon);
    assert!(
        step["what"].as_str().unwrap().contains("auto-released"),
        "{step}"
    );
    assert!(hall(&env).load_item(item_id).unwrap().hold.is_none());
    assert!(env.fake_calls().is_empty());

    // 2. Daemon restarts on a newer hall version before cooldown elapses.
    let env2 = Env::initialized();
    let (id2, _wt2, _) = fixing_item(&env2, "Upgraded hall");
    let item_id2: ItemId = id2.parse().unwrap();
    let mut ev2 = Event::new(
        "fixer",
        Some(item_id2),
        Body::Held {
            kind: HoldKind::RunFailed,
            reason: "the fixer run failed twice: agy permission denied".into(),
            recoverable: Some(true),
            hall_version: Some("0.3.80".into()),
            role: Some("fixer".into()),
            available_fallbacks: vec![],
        },
    );
    ev2.t = t0;
    hall(&env2).append_item(item_id2, &ev2).unwrap();
    hall(&env2).refresh_item_json(item_id2).unwrap();

    let step2 = run_worker_at(&env2, "watchman", &empty, soon);
    assert!(
        step2["what"].as_str().unwrap().contains("auto-released"),
        "{step2}"
    );
    assert!(hall(&env2).load_item(item_id2).unwrap().hold.is_none());
    assert!(env2.fake_calls().is_empty());
}

#[test]
fn human_decision_holds_are_never_auto_released_by_any_trigger() {
    let env = Env::initialized();
    set_config(&env, "engines.fallback", r#"["codex:gpt-5"]"#);
    let t0 = Timestamp::now();
    let cases = [
        (HoldKind::Budget, "reached 800k token cap"),
        (
            HoldKind::RunFailed,
            "the fixer run failed twice: reached its $1.00 per-run cap",
        ),
        (HoldKind::Conflict, "repeated semantic conflicts on main"),
        (HoldKind::Lit, "touches lit path auth/"),
        (HoldKind::Checks, "the checks failed 3 times in a row"),
        (
            HoldKind::Other,
            "someone is changing its worktree (src/a.rs); the Builder leaves it alone",
        ),
        (
            HoldKind::RunFailed,
            "the fixer failed twice: the worktree still has uncommitted changes (retry.rs)",
        ),
    ];
    let mut ids = Vec::new();
    for (i, (kind, reason)) in cases.iter().enumerate() {
        let (id, _wt, _) = fixing_item(&env, &format!("Human hold {i}"));
        let item_id: ItemId = id.parse().unwrap();
        let mut ev = Event::new(
            "fixer",
            Some(item_id),
            Body::Held {
                kind: *kind,
                reason: (*reason).into(),
                recoverable: Some(false),
                hall_version: Some("0.3.80".into()),
                role: Some("fixer".into()),
                available_fallbacks: vec![],
            },
        );
        ev.t = t0;
        hall(&env).append_item(item_id, &ev).unwrap();
        hall(&env).refresh_item_json(item_id).unwrap();
        ids.push(item_id);
    }

    // Also test an escalated item.
    let (esc_id, wt_esc, sha_esc) = fixing_item(&env, "Escalated item");
    append(
        &env,
        &esc_id,
        "fixer",
        Body::FixSubmitted {
            sha: sha_esc.clone(),
            fixes: vec!["F1".into()],
            disputes: vec![],
        },
    );
    append(&env, &esc_id, "assayer", checks(&sha_esc, 2, true, vec![]));
    let mut esc_v = verdict(&sha_esc, 2, vec![], vec![], counts(0, 1, 0, 0));
    if let Body::Verdict { escalated, .. } = &mut esc_v {
        *escalated = true;
    }
    append(&env, &esc_id, "assayer", esc_v);
    let _ = wt_esc;
    assert_eq!(state(&env, &esc_id), "escalated");

    // Fire ALL three triggers simultaneously (48h elapsed, fallback available, newer hall 99.0.0).
    let repo = Repo::discover(&env.repo).unwrap();
    let released =
        auto_release_holds_at(&repo, t0 + SignedDuration::from_hours(48), "99.0.0").unwrap();
    assert!(
        released.is_empty(),
        "human holds must never auto-release: {released:?}"
    );
    for item_id in ids {
        assert!(
            repo.hall.load_item(item_id).unwrap().hold.is_some(),
            "{item_id} was erroneously released"
        );
    }
    assert_eq!(state(&env, &esc_id), "escalated");
}

/// Holds from before `recoverable` was recorded: only a failure that is surely
/// an engine's lets go of them.
#[test]
fn older_holds_are_released_only_for_an_engine_failure() {
    let env = Env::initialized();
    set_config(&env, "engines.fallback", r#"["codex:gpt-5"]"#);
    let t0 = Timestamp::now();
    let twice = "the fixer run failed twice: ";
    let cases = [
        (
            "the writer did not finish the change: A person must choose",
            false,
        ),
        ("reached its $1.00 per-run cap; raise it", false),
        ("reached --max-budget-usd", false),
        ("the working changes do not match the writer report", false),
        ("timed out", false),
        ("agy permission denied in headless mode: read_file", true),
    ];
    for (why, released) in cases {
        for (after, version) in [
            (SignedDuration::from_hours(48), "0.0.1"),
            (SignedDuration::from_secs(1), "99.0.0"),
        ] {
            let (id, _, _) = fixing_item(&env, why);
            let item: ItemId = id.parse().unwrap();
            let mut ev = Event::new(
                "fixer",
                Some(item),
                Body::Held {
                    kind: HoldKind::RunFailed,
                    reason: format!("{twice}{why}"),
                    recoverable: None,
                    hall_version: None,
                    role: None,
                    available_fallbacks: vec![],
                },
            );
            ev.t = t0;
            hall(&env).append_item(item, &ev).unwrap();
            hall(&env).refresh_item_json(item).unwrap();
            let repo = Repo::discover(&env.repo).unwrap();
            let got = auto_release_holds_at(&repo, t0 + after, version).unwrap();
            // An older hold has no version or role: only time lets it go.
            let expected = released && after > SignedDuration::from_hours(1);
            assert_eq!(got.contains(&id), expected, "{why} after {after}");
            env.hall(&env.repo, &["drop", &id, "--reason", "done"]);
        }
    }
}

/// The Architect runs on the Front Desk's engines, not the Builder's.
#[test]
fn a_hold_compares_the_fallbacks_of_the_role_that_failed() {
    for (role, at_once) in [("architect", false), ("resume", false), ("builder", true)] {
        let env = Env::initialized();
        set_config(&env, "roles.build.fallback", r#"["codex:gpt-5"]"#);
        let (id, _) = env.new_item("Held in development");
        let item: ItemId = id.parse().unwrap();
        let why = format!("the {role} run failed twice: timed out");
        let held = Body::held_recoverable(HoldKind::RunFailed, why, role, vec![]);
        append(&env, &id, role, held);
        let repo = Repo::discover(&env.repo).unwrap();
        let since = repo.hall.load_item(item).unwrap().hold.unwrap().since;
        let release = |secs| {
            let at = since + SignedDuration::from_secs(secs);
            auto_release_holds_at(&repo, at, hall_version()).unwrap()
        };
        assert_eq!(!release(299).is_empty(), at_once, "{role}");
        assert_eq!(!release(300).is_empty(), !at_once, "{role}");
    }
}

/// An engine that fails in one repository rests there only.
#[test]
fn a_resting_engine_leaves_other_repositories_and_the_checks_alone() {
    let env = Env::initialized();
    let other = env.root.join("other");
    std::fs::create_dir_all(&other).unwrap();
    git(&other, &["init", "-q", "-b", "main"]);
    commit_file(&other, "README.md", "# other\n");
    assert_eq!(env.hall(&other, &["init"]).code, 0);
    git(&other, &["add", "."]);
    git(&other, &["commit", "-q", "-m", "Adopt Hallmark"]);

    // Here: a broken engine, one item to fix, one to review, one to check.
    let (fixing, _, _) = fixing_item(&env, "To fix");
    let ready = |dir: &Path, title: &str| {
        let r = env.hall(dir, &["new", title, "--no-split"]);
        assert_eq!(r.code, 0, "{}", r.stdout);
        let wt = PathBuf::from(r.json["worktree"].as_str().unwrap());
        commit_file(&wt, "a.rs", "fn a() {}\n");
        assert_eq!(env.hall(&wt, &["ready"]).code, 0);
        r.json["id"].as_str().unwrap().to_string()
    };
    let reviewed = ready(&env.repo, "To review");
    let t0 = Timestamp::now();
    let empty = env.script(json!([]));
    run_worker_at(&env, "assayer", &empty, t0);
    assert_eq!(state(&env, &reviewed), "review");
    let script = env.script(json!([{"role": "fixer", "fail": "permission_denied"}]));
    run_worker_at(&env, "fixer", &script, t0);
    assert_eq!(events(&env, &fixing, "run_failed").len(), 1);
    let checked = ready(&env.repo, "To check");
    // There: one item to check.
    ready(&other, "Elsewhere");

    let script = env.script(json!([]));
    let r = env.hall_fake_at(
        &env.root,
        &script,
        t0 + SignedDuration::from_secs(60),
        &["daemon", "run", "--once"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let steps = r.json["steps"].as_array().unwrap();
    assert!(
        steps.iter().all(|s| s["progress"] != "pause"),
        "{}",
        r.stdout
    );
    let assayed = |repo: &str| {
        steps
            .iter()
            .any(|s| s["repo"] == repo && s["worker"] == "assayer" && s["progress"] == "worked")
    };
    assert!(assayed("other"), "{}", r.stdout);
    assert!(assayed("app"), "checks need no engine: {}", r.stdout);
    assert_eq!(state(&env, &checked), "review");
    assert_eq!(env.fake_calls().len(), 1, "only the fixer's failed run");
}

// --- Criterion 5: Missing worktree recreation in fixer, builder, delivery ----

#[test]
fn missing_worktree_with_existing_branch_is_recreated_in_fixer_builder_and_delivery() {
    // 1. Fixer
    {
        let env = Env::initialized();
        let (id, wt, _) = fixing_item(&env, "Missing fixer wt");
        let branch = git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
        std::fs::remove_dir_all(&wt).unwrap();
        assert!(!wt.exists());
        let script = env.script(json!([{
            "role": "fixer",
            "files": {"retry.rs": "fn retry() { recreated(); }\n"},
            "run": ["git add retry.rs", "git commit -qm \"fix F1\""],
            "structured": {"summary": "fixed", "fixed": ["F1"], "disputed": []}
        }]));
        let step = run_worker_at(&env, "fixer", &script, Timestamp::now());
        assert!(
            step["what"].as_str().unwrap().contains("resubmitted"),
            "{step}"
        );
        assert!(wt.is_dir());
        assert_eq!(git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]), branch);
        assert!(events(&env, &id, "held").is_empty());
        assert!(
            events(&env, &id, "worktree_recovered")
                .iter()
                .any(|e| e["action"] == "recreated")
        );
    }

    // 2. Builder
    {
        let env = builder_env();
        let (id, wt) = env.new_item("Missing builder wt");
        let branch = git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
        std::fs::remove_dir_all(&wt).unwrap();
        assert!(!wt.exists());
        let script = env.script(json!([{
            "role": "builder",
            "files": {"feat.rs": "fn feat() {}\n"},
            "run": [
                "git add feat.rs",
                "git commit -qm \"feat: built after recreate\"",
                "{hall} propose-ready --summary 'built'"
            ]
        }]));
        let step = run_worker_at(&env, "builder", &script, ready_for_builder_at());
        assert!(step["what"].as_str().unwrap().contains("built"), "{step}");
        assert!(wt.is_dir());
        assert_eq!(git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]), branch);
        assert!(events(&env, &id, "held").is_empty());
    }

    // 3. Delivery (clean rebase requires zero model runs!)
    {
        let env = Env::initialized();
        let (id, wt, _) = reopened_delivery_item(
            &env,
            "Missing delivery wt",
            "https://github.com/acme/app/pull/9",
        );
        let branch = git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
        commit_file(&env.repo, "other.rs", "fn other() {}\n");
        append(
            &env,
            &id,
            "delivery",
            Body::RebaseRequested {
                onto: "main".into(),
                reason: "base moved".into(),
                files: vec![],
            },
        );
        std::fs::remove_dir_all(&wt).unwrap();
        assert!(!wt.exists());
        let empty = env.script(json!([]));
        let step = run_worker_at(&env, "delivery", &empty, Timestamp::now());
        assert!(
            step["what"].as_str().unwrap().contains("sent to review"),
            "{step}"
        );
        assert!(wt.is_dir());
        assert_eq!(git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]), branch);
        assert!(events(&env, &id, "held").is_empty());
        assert!(
            env.fake_calls().is_empty(),
            "zero model runs for recreate + clean rebase"
        );
    }
}

#[test]
fn missing_worktree_without_branch_holds_and_creates_no_branch() {
    // 1. Fixer
    {
        let env = Env::initialized();
        let (_id, wt, _) = fixing_item(&env, "Gone branch fixer");
        let branch = git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
        git(
            &env.repo,
            &["worktree", "remove", "--force", wt.to_str().unwrap()],
        );
        git(&env.repo, &["branch", "-D", &branch]);
        let empty = env.script(json!([]));
        let step = run_worker_at(&env, "fixer", &empty, Timestamp::now());
        assert!(step["what"].as_str().unwrap().contains("held"), "{step}");
        assert!(!hallmark::git::branch_exists(&env.repo, &branch));
        assert!(!wt.exists());
        assert!(env.fake_calls().is_empty());
    }

    // 2. Builder
    {
        let env = builder_env();
        let (id, wt) = env.new_item("Gone branch builder");
        let branch = git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
        git(
            &env.repo,
            &["worktree", "remove", "--force", wt.to_str().unwrap()],
        );
        git(&env.repo, &["branch", "-D", &branch]);
        let empty = env.script(json!([]));
        let step = run_worker_at(&env, "builder", &empty, ready_for_builder_at());
        assert!(step["what"].as_str().unwrap().contains("held"), "{step}");
        assert!(!hallmark::git::branch_exists(&env.repo, &branch));
        assert!(!wt.exists());
        assert!(env.fake_calls().is_empty());
        assert_eq!(events(&env, &id, "held").len(), 1);
    }

    // 3. Delivery
    {
        let env = Env::initialized();
        let (id, wt, _) = reopened_delivery_item(
            &env,
            "Gone branch delivery",
            "https://github.com/acme/app/pull/10",
        );
        let branch = git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
        append(
            &env,
            &id,
            "delivery",
            Body::RebaseRequested {
                onto: "main".into(),
                reason: "base moved".into(),
                files: vec![],
            },
        );
        git(
            &env.repo,
            &["worktree", "remove", "--force", wt.to_str().unwrap()],
        );
        git(&env.repo, &["branch", "-D", &branch]);
        let empty = env.script(json!([]));
        let step = run_worker_at(&env, "delivery", &empty, Timestamp::now());
        assert!(step["what"].as_str().unwrap().contains("held"), "{step}");
        assert!(!hallmark::git::branch_exists(&env.repo, &branch));
        assert!(!wt.exists());
        assert!(env.fake_calls().is_empty());
    }
}

// --- Criterion 6: Concurrency / transaction safety invariants ----------------

#[test]
fn concurrent_hold_auto_release_never_releases_the_same_hold_twice() {
    let env = Env::initialized();
    let (id, _wt, _) = fixing_item(&env, "Concurrent release");
    let item_id: ItemId = id.parse().unwrap();
    let t0 = Timestamp::now();
    let mut ev = Event::new(
        "fixer",
        Some(item_id),
        Body::held_recoverable(
            HoldKind::RunFailed,
            "the fixer run failed twice: timeout".into(),
            "fixer",
            vec![],
        ),
    );
    ev.t = t0;
    hall(&env).append_item(item_id, &ev).unwrap();
    hall(&env).refresh_item_json(item_id).unwrap();

    let after = t0 + SignedDuration::from_secs(AUTO_RELEASE_COOLDOWNS_SECS[0]);
    let repo_dir: PathBuf = env.repo.clone();
    let results: Vec<Vec<String>> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let dir = repo_dir.clone();
                s.spawn(move || {
                    let repo = Repo::discover(&dir).unwrap();
                    auto_release_holds_at(&repo, after, hall_version()).unwrap()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let winners: usize = results.iter().filter(|r| !r.is_empty()).count();
    assert_eq!(
        winners, 1,
        "exactly one concurrent worker may release the hold"
    );
    assert_eq!(events(&env, &id, "released").len(), 1);
}

#[test]
fn concurrent_worktree_recreation_recreates_exactly_once() {
    let env = Env::initialized();
    let (id, wt, _) = fixing_item(&env, "Concurrent recreate");
    let item_id: ItemId = id.parse().unwrap();
    let branch = git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
    std::fs::remove_dir_all(&wt).unwrap();
    assert!(!wt.exists());

    let repo_dir: PathBuf = env.repo.clone();
    let statuses: Vec<WorktreeStatus> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let dir = repo_dir.clone();
                s.spawn(move || {
                    let repo = Repo::discover(&dir).unwrap();
                    let item = repo.hall.load_item(item_id).unwrap();
                    ensure_worktree(&repo, &item, "fixer").unwrap()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let recreated_count = statuses
        .iter()
        .filter(|st| **st == WorktreeStatus::Recreated)
        .count();
    assert_eq!(recreated_count, 1, "{statuses:?}");
    assert!(
        statuses
            .iter()
            .all(|st| matches!(st, WorktreeStatus::Recreated | WorktreeStatus::Present)),
        "{statuses:?}"
    );
    assert!(wt.is_dir());
    assert_eq!(git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]), branch);
    assert_eq!(events(&env, &id, "worktree_recovered").len(), 1);
}

#[test]
fn fixer_replaced_lease_protects_new_worker_edits_and_stops_fallback() {
    struct ReplaceLease<'a>(&'a Repo, ItemId);
    impl hallmark::runner::Runner for ReplaceLease<'_> {
        fn run(&self, req: &hallmark::runner::RunRequest) -> hallmark::runner::RunOutcome {
            assert!(req.engine.is_none(), "fallback started after takeover");
            let hall = &self.0.hall;
            hallmark::lease::release(hall, self.1, "first").unwrap();
            hallmark::lease::claim(
                hall,
                self.1,
                "fixer",
                "second",
                SignedDuration::from_mins(10),
            )
            .unwrap();
            std::fs::write(req.cwd.join("retry.rs"), "replacement work").unwrap();
            hallmark::runner::RunOutcome {
                result: None,
                raw: String::new(),
                stderr: String::new(),
                exit_code: Some(1),
                duration_ms: 10,
                failure: Some(hallmark::runner::Failure::Error {
                    message: "codex exec failed: permission denied".into(),
                }),
                left_running: None,
            }
        }
    }

    let env = Env::initialized();
    set_config(&env, "engines.fallback", r#"["codex:gpt-5"]"#);
    let (id, wt, _) = fixing_item(&env, "Replace fixer lease");
    let repo = Repo::discover(&env.repo).unwrap();
    let runner = ReplaceLease(&repo, id.parse().unwrap());
    hallmark::fixer::tick(&hallmark::worker::WorkerCtx {
        repo: &repo,
        runner: &runner,
        holder: "first".into(),
    })
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(wt.join("retry.rs")).unwrap(),
        "replacement work"
    );
}

/// A fixer that may run longer than its budget says keeps its claim as long,
/// and is told to stop once another worker has the item.
#[test]
fn a_fixer_keeps_its_claim_for_its_run_and_sees_when_it_is_gone() {
    struct LongFixer<'a>(&'a Repo, ItemId);
    impl hallmark::runner::Runner for LongFixer<'_> {
        fn run(&self, req: &hallmark::runner::RunRequest) -> hallmark::runner::RunOutcome {
            let hall = &self.0.hall;
            assert_eq!(req.timeout_secs, 7200);
            let lease = hallmark::lease::current(hall, self.1).unwrap();
            let left = lease.expires.duration_since(Timestamp::now());
            assert!(left > SignedDuration::from_hours(2), "{left}");
            let watch = req.lease.as_ref().expect("the fixer's claim is watched");
            assert!(!watch.lost());
            hallmark::lease::release(hall, self.1, "first").unwrap();
            assert!(watch.lost(), "it hasn't submitted a fix");
            let ttl = SignedDuration::from_mins(10);
            hallmark::lease::claim(hall, self.1, "fixer", "second", ttl).unwrap();
            assert!(watch.lost());
            hallmark::runner::RunOutcome {
                result: None,
                raw: String::new(),
                stderr: String::new(),
                exit_code: None,
                duration_ms: 10,
                failure: Some(hallmark::runner::Failure::TakenOver),
                left_running: None,
            }
        }
    }
    let env = Env::initialized();
    set_config(&env, "roles.fix.timeout", r#""2h""#);
    let (id, _, _) = fixing_item(&env, "Long fix");
    let repo = Repo::discover(&env.repo).unwrap();
    let item: ItemId = id.parse().unwrap();
    hallmark::fixer::tick(&hallmark::worker::WorkerCtx {
        repo: &repo,
        runner: &LongFixer(&repo, item),
        holder: "first".into(),
    })
    .unwrap();
    let now = hallmark::lease::current(&repo.hall, item).unwrap();
    assert_eq!(now.holder, "second", "the new claim stays");
    assert!(events(&env, &id, "run_failed").is_empty());
}

#[test]
fn fixer_running_hall_fixed_has_no_takeover_and_clears_routing_backoff() {
    let env = Env::initialized();
    set_config(&env, "engines.fallback", r#"["codex:gpt-5"]"#);
    let (id, wt, _) = fixing_item(&env, "Fixer runs hall fixed");
    let item_id: ItemId = id.parse().unwrap();

    // Seed an expired primary backoff + active fallback state in engine-limits.json.
    let expired = Timestamp::now() - SignedDuration::from_secs(60);
    let limits_path = hall(&env).root.join("engine-limits.json");
    std::fs::write(
        &limits_path,
        serde_json::to_vec(&json!({
            "version": hall_version(),
            "limits": {},
            "backoffs": {
                "claude": {"failures": 1, "until": expired, "reason": "permission denied"}
            },
            "last": {
                "fixer": {"engine": "codex", "model": "gpt-5"}
            },
            "exhausted": ["fixer"],
            "broken": ["fixer"]
        }))
        .unwrap(),
    )
    .unwrap();

    let script = env.script(json!([{
        "role": "fixer",
        "files": {"retry.rs": "fn retry() { fixed_via_cli(); }\n"},
        "run": [
            "git add retry.rs",
            "git commit -qm \"fix F1\"",
            format!("{{hall}} fixed F1 --item {id}")
        ],
        "structured": {"summary": "fixed F1", "fixed": ["F1"], "disputed": []}
    }]));
    let step = run_worker_at(&env, "fixer", &script, Timestamp::now());
    assert!(
        step["what"].as_str().unwrap().contains("resubmitted"),
        "{step}"
    );
    assert_eq!(state(&env, &id), "checks");
    assert_eq!(
        git(&wt, &["show", "HEAD:retry.rs"]).trim(),
        "fn retry() { fixed_via_cli(); }"
    );

    // hall_run_end in the fixer's stream must record NO takeover failure.
    let runs_dir = hall(&env).item_dir(item_id).join("runs");
    let stream_path = std::fs::read_dir(&runs_dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| p.extension().and_then(|s| s.to_str()) == Some("jsonl"))
        .expect("fixer stream file");
    let stream = std::fs::read_to_string(&stream_path).unwrap();
    let end_line: Value = stream
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v["type"] == "hall_run_end")
        .expect("hall_run_end line");
    assert!(
        end_line.get("failure").is_none() || end_line["failure"].is_null(),
        "hall_run_end must not record a takeover failure: {end_line}"
    );

    // routing::run's success branch must have cleared primary backoff/fallback state.
    let state_after: Value = serde_json::from_slice(&std::fs::read(&limits_path).unwrap()).unwrap();
    assert!(
        state_after["backoffs"].get("claude").is_none(),
        "primary backoff should be cleared: {state_after}"
    );
    assert!(
        state_after["last"].get("fixer").is_none(),
        "fallback last entry should be cleared: {state_after}"
    );
    assert!(
        !state_after["exhausted"]
            .as_array()
            .unwrap()
            .contains(&json!("fixer")),
        "exhausted should be cleared: {state_after}"
    );
}

#[test]
fn delivery_resolve_preserves_rebase_when_lease_is_lost_mid_run() {
    struct LoseLeaseRunner {
        hall_root: PathBuf,
        item_id: ItemId,
    }
    impl hallmark::runner::Runner for LoseLeaseRunner {
        fn run(&self, req: &hallmark::runner::RunRequest) -> hallmark::runner::RunOutcome {
            let lease_file = self
                .hall_root
                .join("leases")
                .join(format!("{}.json", self.item_id));
            let _ = std::fs::remove_file(&lease_file);
            assert!(
                req.lease.as_ref().is_some_and(|l| l.lost()),
                "delivery resolve must watch its lease"
            );
            hallmark::runner::RunOutcome {
                result: None,
                raw: String::new(),
                stderr: String::new(),
                exit_code: None,
                duration_ms: 10,
                failure: Some(hallmark::runner::Failure::TakenOver),
                left_running: None,
            }
        }
    }

    let env = Env::initialized();
    let (id, wt, _) = reopened_delivery_item(
        &env,
        "Delivery lease lost mid-resolve",
        "https://github.com/acme/app/pull/15",
    );
    let item_id: ItemId = id.parse().unwrap();
    commit_file(&env.repo, "retry.rs", "fn retry() { main_conflict(); }\n");
    append(
        &env,
        &id,
        "delivery",
        Body::RebaseRequested {
            onto: "main".into(),
            reason: "base moved".into(),
            files: vec![],
        },
    );

    let repo = Repo::discover(&env.repo).unwrap();
    let runner = LoseLeaseRunner {
        hall_root: repo.hall.root.clone(),
        item_id,
    };
    let ctx = hallmark::worker::WorkerCtx {
        repo: &repo,
        runner: &runner,
        holder: "delivery-test".into(),
    };
    let _ = hallmark::delivery::tick(&ctx).unwrap();
    assert!(
        hallmark::git::rebase_in_progress(&wt),
        "delivery::resolve must not abort the worktree rebase after losing its lease"
    );
}

#[test]
fn budget_holds_from_run_metered_are_non_recoverable() {
    check_budget_hold(false);
    check_budget_hold(true);
}

fn check_budget_hold(uncapped: bool) {
    let env = Env::initialized();
    if uncapped {
        let result = env.hall(&env.repo, &["config", "set", "budget.fix.max_usd", "none"]);
        assert_eq!(result.code, 0, "{}", result.stdout);
    }
    set_config(&env, "engines.fallback", r#"["codex:gpt-5"]"#);
    let (id, _wt, _) = fixing_item(&env, "Budget cap item");
    let item_id: ItemId = id.parse().unwrap();
    let t0 = Timestamp::now();

    let script = env.script(json!([
        {"role": "fixer", "fail": "budget"},
        {"role": "fixer", "fail": "budget"}
    ]));
    run_worker_at(&env, "fixer", &script, t0);
    run_worker_at(&env, "fixer", &script, t0 + SignedDuration::from_secs(5));

    let held = events(&env, &id, "held");
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(
        held[0]["reason"].as_str().unwrap().contains("per-run cap"),
        !uncapped
    );
    assert_eq!(
        held[0]["recoverable"],
        json!(false),
        "Failure::Budget hold must be non-recoverable: {:?}",
        held[0]
    );

    let repo = Repo::discover(&env.repo).unwrap();
    let released =
        auto_release_holds_at(&repo, t0 + SignedDuration::from_hours(48), "99.0.0").unwrap();
    assert!(
        released.is_empty(),
        "budget hold must never auto-release: {released:?}"
    );
    assert!(repo.hall.load_item(item_id).unwrap().hold.is_some());
}

#[test]
fn already_available_fallback_does_not_bypass_hold_cooldown() {
    let env = Env::initialized();
    set_config(&env, "engines.fallback", r#"["codex:gpt-5"]"#);
    let (id, _wt, _) = fixing_item(&env, "Fallback already configured");
    let item_id: ItemId = id.parse().unwrap();
    let t0 = Timestamp::now();

    let mut ev = Event::new(
        "fixer",
        Some(item_id),
        Body::held_recoverable(
            HoldKind::RunFailed,
            "the fixer run failed twice: timeout".into(),
            "fixer",
            vec!["codex".into()],
        ),
    );
    ev.t = t0;
    hall(&env).append_item(item_id, &ev).unwrap();
    hall(&env).refresh_item_json(item_id).unwrap();

    let repo = Repo::discover(&env.repo).unwrap();
    let before = t0 + SignedDuration::from_secs(AUTO_RELEASE_COOLDOWNS_SECS[0] - 1);
    assert!(
        auto_release_holds_at(&repo, before, hall_version())
            .unwrap()
            .is_empty(),
        "already-available fallback must not bypass cooldown"
    );
    assert!(repo.hall.load_item(item_id).unwrap().hold.is_some());

    // Once cooldown elapses, it releases.
    let at_edge = t0 + SignedDuration::from_secs(AUTO_RELEASE_COOLDOWNS_SECS[0]);
    let released = auto_release_holds_at(&repo, at_edge, hall_version()).unwrap();
    assert_eq!(released, vec![id]);
    assert!(repo.hall.load_item(item_id).unwrap().hold.is_none());
}

/// A writer that ran and said it can't go on needs an answer, not another run.
#[test]
fn a_writer_that_asks_for_a_person_twice_stays_held() {
    let env = Env::initialized();
    set_config(&env, "roles.fix.engine", r#""codex""#);
    let (id, _wt, _) = fixing_item(&env, "Needs a decision");
    let item: ItemId = id.parse().unwrap();
    let refusal = json!({"role": "fixer", "structured": {
        "complete": false, "files": [], "fixed": [], "disputed": [],
        "summary": "A person must choose the retention period",
    }});
    let script = env.script(json!([refusal, refusal]));
    let t0 = Timestamp::now();
    run_worker_at(&env, "fixer", &script, t0);
    run_worker_at(&env, "fixer", &script, t0);
    let held = events(&env, &id, "held");
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0]["recoverable"], json!(false));
    assert!(held[0]["reason"].as_str().unwrap().contains("retention"));

    // A new fallback, a newer hall and a day's wait: none of them is an answer.
    set_config(
        &env,
        "engines.fallback",
        r#"["antigravity:gemini-4-neon-high"]"#,
    );
    let repo = Repo::discover(&env.repo).unwrap();
    let later = t0 + SignedDuration::from_hours(24);
    let gone = auto_release_holds_at(&repo, later, "99.0.0").unwrap();
    assert!(gone.is_empty(), "{gone:?}");
    assert!(hall(&env).load_item(item).unwrap().hold.is_some());
}

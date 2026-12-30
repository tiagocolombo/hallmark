//! ADR 0048: the merger merges each shipped PR once it is ready, one at a
//! time per base, in dependency order. Everything goes to a local bare
//! remote and a fake `gh` that keeps one file per PR.

use std::path::{Path, PathBuf};

use crate::c_support::*;
use crate::common::{Env, commit_file, git, p};
use hallmark::event::Body;
use serde_json::{Value, json};

fn url(n: u64) -> String {
    format!("https://github.com/acme/app/pull/{n}")
}

/// A fake `gh`: `pr view <url>` prints `pr-<n>.json` (or `state-<n>.txt`
/// with `--jq`), or fails when `n` is an issue (`issue-<n>.txt`, which
/// `issue view` prints), `pr merge` merges unless `merge-fails` exists,
/// `api` (the base tip's check runs) prints `tip-checks.json` or fails, and
/// every call is logged.
fn fake_gh(env: &Env) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let dir = env.root.join("gh-fake");
    std::fs::create_dir_all(&dir).unwrap();
    let d = p(&dir);
    let gh = dir.join("gh");
    std::fs::write(
        &gh,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{d}/calls.log'\nn=${{3##*/}}\ncase \"$1 $2\" in\n  'pr view') if [ -f \"{d}/issue-$n.txt\" ]; then echo 'GraphQL: Could not resolve to a PullRequest' >&2; exit 1; fi; case \"$*\" in *--jq*) cat \"{d}/state-$n.txt\" 2>/dev/null || echo OPEN ;; *) cat \"{d}/pr-$n.json\" ;; esac ;;\n  'pr merge') if [ -f '{d}/merge-fails' ]; then echo 'GraphQL: Base branch was modified' >&2; exit 1; fi; echo MERGED > \"{d}/state-$n.txt\"; echo \"merged $3\" ;;\n  'issue view') cat \"{d}/issue-$n.txt\" 2>/dev/null || exit 1 ;;\n  'api '*) cat '{d}/tip-checks.json' 2>/dev/null || exit 1 ;;\n  *) exit 1 ;;\nesac\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    gh
}

/// PR `n` as `gh pr view` prints it.
fn pr(gh: &Path, n: u64, mergeable: &str, oid: &str, body: &str, reviews: Value) {
    pr_with_base(gh, n, mergeable, oid, "main", body, reviews);
}

fn pr_with_base(
    gh: &Path,
    n: u64,
    mergeable: &str,
    oid: &str,
    base: &str,
    body: &str,
    reviews: Value,
) {
    let v = json!({"state": "OPEN", "mergeable": mergeable, "headRefOid": oid,
                   "baseRefName": base, "body": body, "reviews": reviews});
    std::fs::write(
        gh.parent().unwrap().join(format!("pr-{n}.json")),
        v.to_string(),
    )
    .unwrap();
}

fn set_pr_base(gh: &Path, n: u64, base: &str) {
    let p = gh.parent().unwrap().join(format!("pr-{n}.json"));
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    v["baseRefName"] = json!(base);
    std::fs::write(&p, v.to_string()).unwrap();
}

fn calls(gh: &Path) -> String {
    std::fs::read_to_string(gh.parent().unwrap().join("calls.log")).unwrap_or_default()
}

fn stack(env: &Env) -> PathBuf {
    let gh = fake_gh(env);
    let d = p(gh.parent().unwrap());
    let script = std::fs::read_to_string(&gh).unwrap().replace(
        "n=${3##*/}",
        &format!(
            r#"case "$*" in
  "pr merge "*)
    echo 'GraphQL: This pull request is part of a stack and must be merged using the asynchronous merge REST API.' >&2
    exit 1 ;;
  api*merge-async*)
    cat '{d}/result'
    test ! -f '{d}/refused'
    exit $? ;;
esac
n=${{3##*/}}"#
        ),
    );
    std::fs::write(&gh, script).unwrap();
    result(&gh, "pending", "working");
    gh
}

fn result(gh: &Path, status: &str, message: &str) {
    let body = json!({"status":status,"details":{"uuid":"abc","message":message}});
    std::fs::write(gh.parent().unwrap().join("result"), body.to_string()).unwrap();
}

/// Verifies `MergerAsync` invariants `AtMostOneMergedEvent` and `AtMostOneActiveRequest`.
#[test]
fn stack_resumes_one_request_and_blocks_the_base_until_delivery() {
    let env = Env::initialized();
    setup(&env);
    let gh = stack(&env);
    let (id, _, sha) = shipped(&env, &gh, 1, "a.rs");
    let (next, _, _) = shipped(&env, &gh, 2, "b.rs");
    pass(&env, &gh);
    let log = calls(&gh);
    let put = log.lines().find(|l| l.contains("PUT")).unwrap();
    assert!(put.contains("repos/acme/app/pulls/1/merge-async"));
    assert!(put.contains(&format!("sha={sha}")));
    assert!(put.contains("merge_method=squash"));
    assert!(events(&env, &id, "pr_merged").is_empty());
    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &id)["status"], "merging");
    assert_eq!(status_of(&q, &next)["status"], "queued");
    // Restart before the next 20-second pass. Neither worker polls early.
    for worker in ["merger", "delivery-watch"] {
        let out = env
            .cmd(&env.repo)
            .env("HALL_GH", &gh)
            .args(["--json", "daemon", "run", "--once", "--only", worker])
            .output()
            .unwrap();
        assert!(out.status.success());
    }
    assert!(!calls(&gh).contains("merge-async/abc"));
    pass(&env, &gh);
    assert!(events(&env, &id, "pr_merged").is_empty());
    assert_eq!(calls(&gh).matches("merge-async/abc").count(), 1);
    result(&gh, "merged", "done");
    pass(&env, &gh);
    pass(&env, &gh);
    let merged = events(&env, &id, "pr_merged");
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0]["sha"], sha);
    assert_eq!(calls(&gh).matches("PUT").count(), 1);
    assert_eq!(calls(&gh).matches("pr merge ").count(), 1);
    assert_eq!(
        calls(&gh).matches(&format!("pr view {}", url(1))).count(),
        1
    );
}

#[test]
fn stack_refusal_failure_timeout_and_retry() {
    let env = Env::initialized();
    setup(&env);
    set_config(
        &env,
        "merge.command",
        "\"gh pr merge {pr} --rebase --match-head-commit {pr_head}\"",
    );
    let gh = stack(&env);
    let (id, _, sha) = shipped(&env, &gh, 1, "a.rs");
    pr(&gh, 1, "MERGEABLE", "changed", "", json!([]));
    pass(&env, &gh);
    assert!(!calls(&gh).contains("merge-async"));
    pr(&gh, 1, "MERGEABLE", &sha, "", json!([]));
    let refused = gh.parent().unwrap().join("refused");
    std::fs::write(&refused, "").unwrap();
    result(&gh, "failed", "head changed");
    let check = |reason: &str| {
        let held = events(&env, &id, "held");
        let h = held.last().unwrap();
        assert_eq!(h["kind"], "merge_failed");
        assert!(h["reason"].as_str().unwrap().contains(reason), "{h}");
        assert!(events(&env, &id, "pr_merged").is_empty());
        let runs = env.repo.join(format!(".git/hallmark/items/{id}/runs"));
        assert!(std::fs::read_dir(runs).unwrap().flatten().any(|e| {
            e.file_name().to_string_lossy().ends_with("-merge.log")
                && std::fs::read_to_string(e.path()).unwrap().contains(reason)
        }));
        assert_eq!(
            env.hall(&env.repo, &["retry", &id, "--reason", "again"])
                .code,
            0
        );
    };
    pass(&env, &gh);
    check("head changed");
    assert!(calls(&gh).contains("merge_method=rebase"));
    std::fs::remove_file(refused).unwrap();
    result(&gh, "pending", "working");
    pass(&env, &gh);
    result(&gh, "failed", "rules blocked");
    pass(&env, &gh);
    check("rules blocked");
    result(&gh, "pending", "working");
    pass(&env, &gh);
    edit_journal(&env, &id, |v| {
        if v["event"] == "pr_merge_requested" {
            v["t"] = json!(jiff::Timestamp::now() - jiff::SignedDuration::from_mins(11));
        }
    });
    // Even a transition into the merge queue cannot extend the deadline.
    result(&gh, "enqueued", "queued");
    pass(&env, &gh);
    check("10 minutes");
    result(&gh, "pending", "working");
    pass(&env, &gh);
    result(&gh, "enqueued", "queued");
    pass(&env, &gh);
    assert!(events(&env, &id, "pr_merged").is_empty());
    std::fs::write(
        gh.parent().unwrap().join("pr-1.json"),
        json!({"state":"MERGED","headRefOid":sha,"mergeable":"UNKNOWN"}).to_string(),
    )
    .unwrap();
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "pr_merged").len(), 1);
    assert_eq!(calls(&gh).matches("PUT").count(), 4);
}

#[test]
fn stack_never_adopts_another_heads_request() {
    let env = Env::initialized();
    setup(&env);
    set_config(
        &env,
        "merge.command",
        "\"gh pr merge {pr} --merge --match-head-commit {pr_head}\"",
    );
    let gh = stack(&env);
    let (id, _, _) = shipped(&env, &gh, 1, "a.rs");
    let dir = gh.parent().unwrap();
    std::fs::write(dir.join("refused"), "").unwrap();
    std::fs::write(
        dir.join("result"),
        json!({
            "status":"pending", "details":{"expected_head_sha":"another","uuid":"other"}
        })
        .to_string(),
    )
    .unwrap();
    pass(&env, &gh);
    assert!(calls(&gh).contains("merge_method=merge"));
    assert_eq!(events(&env, &id, "held")[0]["kind"], "merge_failed");
    assert!(
        events(&env, &id, "pr_merge_requested")
            .iter()
            .all(|e| e["uuid"].is_null())
    );
    assert!(events(&env, &id, "pr_merged").is_empty());
}

/// Verifies `MergerAsync` invariant `OnlyShippedHeadAndBaseMerge` on retargeted PRs.
#[test]
fn stack_refuses_retargeted_pr_with_unchanged_head() {
    let env = Env::initialized();
    setup(&env);
    let gh = stack(&env);
    let (id, _, sha) = shipped(&env, &gh, 1, "a.rs");
    // Retargeted on GitHub onto an unapproved branch while head stays at `sha`.
    pr_with_base(&gh, 1, "MERGEABLE", &sha, "unapproved-pr", "", json!([]));
    let q = queue(&env, &gh);
    let e = status_of(&q, &id);
    assert_eq!(e["status"], "not_ours", "{q}");
    assert!(e["why"].as_str().unwrap().contains("unapproved-pr"), "{q}");
    pass(&env, &gh);
    assert!(!calls(&gh).contains("merge-async"));
    assert!(events(&env, &id, "pr_merged").is_empty());
}

#[test]
fn stack_already_merged_response_verifies_head() {
    let env = Env::initialized();
    setup(&env);
    let gh = stack(&env);
    let (id, _, _sha) = shipped(&env, &gh, 1, "a.rs");
    let d = p(gh.parent().unwrap());
    // When PUT runs, simulate another actor having pushed and merged B (`other-head`)
    // before the PUT: GitHub returns 200 status=merged with no expected_head_sha.
    let script = std::fs::read_to_string(&gh).unwrap().replace(
        &format!(
            r#"  api*merge-async*)
    cat '{d}/result'
    test ! -f '{d}/refused'
    exit $? ;;"#
        ),
        &format!(
            r#"  api*merge-async*)
    printf '{{"state":"MERGED","mergeable":"UNKNOWN","headRefOid":"other-head","baseRefName":"main"}}' > '{d}/pr-1.json'
    printf '{{"status":"merged","details":{{"sha":"mergecommit999"}}}}'
    exit 0 ;;"#
        ),
    );
    std::fs::write(&gh, script).unwrap();
    pass(&env, &gh);
    assert!(events(&env, &id, "pr_merged").is_empty());
    let held = events(&env, &id, "held");
    assert_eq!(held.len(), 1);
    assert_eq!(held[0]["kind"], "merge_failed");
    assert!(
        held[0]["reason"]
            .as_str()
            .unwrap()
            .contains("not shipped head"),
        "{held:?}"
    );

    // Same-head immediate already-merged response DOES record pr_merged.
    let (id2, _, sha2) = shipped(&env, &gh, 2, "b.rs");
    let script2 = std::fs::read_to_string(&gh)
        .unwrap()
        .replace("other-head", &sha2)
        .replace("pr-1.json", "pr-2.json");
    std::fs::write(&gh, script2).unwrap();
    pass(&env, &gh);
    let merged = events(&env, &id2, "pr_merged");
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0]["sha"], sha2);
}

/// Verifies `MergerAsync` invariants `SingleBaseMerge`, `AtMostOneActiveRequest`,
/// and `AtMostOneMergedEvent` across a crash after PUT.
#[test]
fn stack_crash_after_put_preserves_base_reservation_and_reconciles() {
    let env = Env::initialized();
    setup(&env);
    let gh = stack(&env);
    let (first, _, sha1) = shipped(&env, &gh, 1, "a.rs");
    let (second, _, _) = shipped(&env, &gh, 2, "b.rs");
    let d = gh.parent().unwrap();
    // Simulate a lost response / crash right after GitHub accepted PUT:
    // non-zero exit with no JSON body.
    std::fs::write(d.join("result"), "").unwrap();
    std::fs::write(d.join("refused"), "").unwrap();
    pass(&env, &gh);
    // Intent was journaled before PUT; no hold and no pr_merged yet.
    assert!(events(&env, &first, "held").is_empty());
    assert!(events(&env, &first, "pr_merged").is_empty());
    assert_eq!(events(&env, &first, "pr_merge_requested").len(), 1);
    assert_eq!(
        events(&env, &first, "pr_merge_requested")[0]["submitting"],
        true
    );
    // Even if `first` now looks unready, the base stays reserved so `second` cannot merge.
    pr(&gh, 1, "CONFLICTING", &sha1, "", json!([]));
    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &first)["status"], "merging", "{q}");
    assert_eq!(status_of(&q, &second)["status"], "queued", "{q}");
    // On restart, repeat PUT gets 409 with the existing UUID for the same head and adopts it.
    std::fs::write(
        d.join("result"),
        json!({
            "status": "pending",
            "details": {"expected_head_sha": sha1, "uuid": "recovered-uuid"}
        })
        .to_string(),
    )
    .unwrap();
    pass(&env, &gh);
    assert!(events(&env, &second, "pr_merged").is_empty());
    assert!(events(&env, &first, "held").is_empty());
    // Next poll uses the recovered UUID and records pr_merged once merged.
    std::fs::remove_file(d.join("refused")).unwrap();
    result(&gh, "merged", "done");
    pass(&env, &gh);
    assert!(calls(&gh).contains("merge-async/recovered-uuid"));
    let merged = events(&env, &first, "pr_merged");
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0]["sha"], sha1);
}

/// Verifies `MergerAsync` invariants `NoReopenWhilePending` and `NoDeliverWhilePending` under
/// concurrent delivery-watch.
#[test]
fn delivery_watch_cannot_discard_or_deliver_active_pending_merge() {
    let env = Env::initialized();
    setup(&env);
    let gh = stack(&env);
    let (id, _, sha) = shipped(&env, &gh, 1, "a.rs");
    let d = p(gh.parent().unwrap());
    let journal = p(&hall(&env).item_events(id.parse().unwrap()));
    let now = jiff::Timestamp::now()
        .display_with_offset(jiff::tz::Offset::UTC)
        .to_string();
    let comment_at = (jiff::Timestamp::now() + jiff::SignedDuration::from_secs(60))
        .display_with_offset(jiff::tz::Offset::UTC)
        .to_string();
    // Case 1: delivery-watch selects the item before pending_merge exists, then while
    // `gh pr view` is in flight, merger journals `pr_merge_requested`, and `gh pr view`
    // returns a new trusted comment. `reopen_by` must refuse to discard pending_merge.
    let pr_with_comment = json!({
        "number": 1,
        "title": "Change a.rs",
        "url": url(1),
        "state": "OPEN",
        "mergeable": "MERGEABLE",
        "headRefName": "hm/H-0001",
        "baseRefName": "main",
        "headRefOid": sha,
        "reviews": [],
        "comments": [{
            "author": {"login": "alice"},
            "authorAssociation": "MEMBER",
            "body": "please rename this variable",
            "createdAt": comment_at
        }]
    });
    std::fs::write(
        gh.parent().unwrap().join("pr-1.json"),
        pr_with_comment.to_string(),
    )
    .unwrap();
    let hook_line = format!(
        r#"{{"v":1,"t":"{now}","actor":"merger","item":"{id}","event":"pr_merge_requested","sha":"{sha}","uuid":"race-uuid"}}"#
    );
    let script = std::fs::read_to_string(&gh).unwrap().replace(
        "  'pr view')",
        &format!(
            r#"  'pr view')
    if [ -f '{d}/inject-pending' ]; then
      rm -f '{d}/inject-pending'
      cat '{d}/inject-line' >> "$(cat '{d}/inject-journal')"
    fi
    "#
        ),
    );
    std::fs::write(&gh, script).unwrap();
    std::fs::write(
        gh.parent().unwrap().join("inject-line"),
        format!("{hook_line}\n"),
    )
    .unwrap();
    std::fs::write(gh.parent().unwrap().join("inject-journal"), &journal).unwrap();
    std::fs::write(gh.parent().unwrap().join("inject-pending"), "").unwrap();
    let out = env
        .cmd(&env.repo)
        .env("HALL_GH", &gh)
        .args([
            "--json",
            "daemon",
            "run",
            "--once",
            "--only",
            "delivery-watch",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(calls(&gh).contains(&format!("pr view {}", url(1))));
    assert!(events(&env, &id, "reopened").is_empty());
    assert!(events(&env, &id, "feedback_requested").is_empty());

    // Case 2: fresh item with no pr_merge_requested yet is selected by watch_tick, then
    // while `gh pr view` is in flight, merger journals `pr_merge_requested` and `gh pr view`
    // returns MERGED. `read_pr`'s Delivered transaction must refuse to append Delivered.
    let (id2, _, sha2) = shipped(&env, &gh, 2, "b.rs");
    let journal2 = p(&hall(&env).item_events(id2.parse().unwrap()));
    let hook_line2 = format!(
        r#"{{"v":1,"t":"{now}","actor":"merger","item":"{id2}","event":"pr_merge_requested","sha":"{sha2}","uuid":"race-uuid-2"}}"#
    );
    std::fs::write(
        gh.parent().unwrap().join("pr-2.json"),
        json!({"state":"MERGED","mergeable":"UNKNOWN","headRefOid":sha2,"baseRefName":"main"})
            .to_string(),
    )
    .unwrap();
    std::fs::write(
        gh.parent().unwrap().join("inject-line"),
        format!("{hook_line2}\n"),
    )
    .unwrap();
    std::fs::write(gh.parent().unwrap().join("inject-journal"), &journal2).unwrap();
    std::fs::write(gh.parent().unwrap().join("inject-pending"), "").unwrap();
    let out = env
        .cmd(&env.repo)
        .env("HALL_GH", &gh)
        .args([
            "--json",
            "daemon",
            "run",
            "--once",
            "--only",
            "delivery-watch",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(
        !gh.parent().unwrap().join("inject-pending").exists(),
        "gh pr view did not run the injection hook"
    );
    assert!(calls(&gh).contains(&format!("pr view {}", url(2))));
    assert_eq!(events(&env, &id2, "pr_merge_requested").len(), 1);
    assert!(events(&env, &id2, "delivered").is_empty());
}

/// Verifies `MergerAsync` invariant `NoPendingOnHold`: terminal failure frees the base.
#[test]
fn stack_terminal_failure_unblocks_other_prs_on_base() {
    let env = Env::initialized();
    setup(&env);
    let gh = stack(&env);
    let (first, _, _) = shipped(&env, &gh, 1, "a.rs");
    let (second, _, sha2) = shipped(&env, &gh, 2, "b.rs");
    // Pass 1: first submits async merge -> pending; second is queued.
    pass(&env, &gh);
    assert_eq!(status_of(&queue(&env, &gh), &first)["status"], "merging");
    assert_eq!(status_of(&queue(&env, &gh), &second)["status"], "queued");
    // Pass 2: first returns definitive failed -> held merge_failed and pending cleared.
    result(&gh, "failed", "branch rules blocked");
    pass(&env, &gh);
    assert_eq!(events(&env, &first, "held")[0]["kind"], "merge_failed");
    assert_eq!(status_of(&queue(&env, &gh), &first)["status"], "held");
    assert_eq!(status_of(&queue(&env, &gh), &second)["status"], "ready");
    // Pass 3: WITHOUT retrying or closing first, second can merge on the same base!
    result(&gh, "merged", "done");
    std::fs::write(
        gh.parent().unwrap().join("pr-2.json"),
        json!({"state":"MERGED","mergeable":"UNKNOWN","headRefOid":sha2,"baseRefName":"main"})
            .to_string(),
    )
    .unwrap();
    // Keep pr-2 OPEN for judge, then switch to MERGED during PUT? Simpler: second gets pending then merged!
    pr(&gh, 2, "MERGEABLE", &sha2, "", json!([]));
    result(&gh, "pending", "working");
    pass(&env, &gh);
    result(&gh, "merged", "done");
    pass(&env, &gh);
    assert_eq!(events(&env, &second, "pr_merged").len(), 1);
    assert_eq!(events(&env, &second, "pr_merged")[0]["sha"], sha2);
}

#[cfg(unix)]
#[test]
fn stack_stalled_gh_call_is_bounded_by_deadline() {
    let env = Env::initialized();
    setup(&env);
    let gh = stack(&env);
    let (id, _, _) = shipped(&env, &gh, 1, "a.rs");
    pass(&env, &gh);
    // Age the pending request to 1 second before the 10-minute deadline.
    edit_journal(&env, &id, |v| {
        if v["event"] == "pr_merge_requested" {
            v["t"] = json!(jiff::Timestamp::now() - jiff::SignedDuration::from_secs(599));
        }
    });
    let d = p(gh.parent().unwrap());
    let script = std::fs::read_to_string(&gh).unwrap().replace(
        &format!(
            r#"  api*merge-async*)
    cat '{d}/result'
    test ! -f '{d}/refused'
    exit $? ;;"#
        ),
        "  api*merge-async*)\n    sleep 30\n    exit 0 ;;",
    );
    std::fs::write(&gh, script).unwrap();
    let start = std::time::Instant::now();
    pass(&env, &gh);
    assert!(
        start.elapsed() < std::time::Duration::from_secs(10),
        "stalled gh call was not bounded by remaining deadline"
    );
    let held = events(&env, &id, "held");
    assert_eq!(held.len(), 1);
    assert_eq!(held[0]["kind"], "merge_failed");
    assert!(held[0]["reason"].as_str().unwrap().contains("10 minutes"));
}

#[test]
fn stack_poll_interval_enforced_per_request_across_restarts() {
    let env = Env::initialized();
    setup(&env);
    let gh = stack(&env);
    let (id, _, _) = shipped(&env, &gh, 1, "a.rs");
    pass(&env, &gh);
    // Simulate a slow preceding pass: `last` is 25s old, but `polled[id]` was just saved.
    let state_path = env.repo.join(".git/hallmark/merger.json");
    let mut v: Value =
        serde_json::from_str(&std::fs::read_to_string(&state_path).unwrap()).unwrap();
    assert!(
        v["polled"].get(&id).is_some(),
        "per-request poll timestamp must be persisted: {v}"
    );
    let old = (jiff::Timestamp::now() - jiff::SignedDuration::from_secs(25))
        .display_with_offset(jiff::tz::Offset::UTC)
        .to_string();
    v["last"] = json!(old);
    std::fs::write(&state_path, v.to_string()).unwrap();
    // Next pass runs (since `last` is >20s old), but must NOT poll `id` again!
    let out = env
        .cmd(&env.repo)
        .env("HALL_GH", &gh)
        .args(["--json", "daemon", "run", "--once", "--only", "merger"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(!calls(&gh).contains("merge-async/abc"));

    // Now age both `last` and `polled[id]` past EVERY so `poll_merge` actually polls.
    // Snapshot `merger.json` from inside the `gh` lookup to prove `polled[id]` is
    // persisted BEFORE issuing the lookup (surviving a crash before end-of-pass save).
    let d = p(gh.parent().unwrap());
    let state_str = p(&state_path);
    let script = std::fs::read_to_string(&gh).unwrap().replace(
        &format!(
            r#"  api*merge-async*)
    cat '{d}/result'
    test ! -f '{d}/refused'
    exit $? ;;"#
        ),
        &format!(
            r#"  api*merge-async*)
    cp '{state_str}' '{d}/merger-during-poll.json'
    cat '{d}/result'
    test ! -f '{d}/refused'
    exit $? ;;"#
        ),
    );
    std::fs::write(&gh, script).unwrap();
    v["polled"][&id] = json!(old);
    std::fs::write(&state_path, v.to_string()).unwrap();
    let out = env
        .cmd(&env.repo)
        .env("HALL_GH", &gh)
        .args(["--json", "daemon", "run", "--once", "--only", "merger"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(calls(&gh).matches("merge-async/abc").count(), 1);
    let during_raw =
        std::fs::read_to_string(gh.parent().unwrap().join("merger-during-poll.json")).unwrap();
    let mut during: Value = serde_json::from_str(&during_raw).unwrap();
    let during_polled = during["polled"][&id]
        .as_str()
        .expect("poll_merge must persist polled[id] before issuing lookup");
    assert_ne!(
        during_polled, old,
        "poll_merge must refresh polled[id] before issuing lookup: {during}"
    );
    // Simulate interruption before end-of-pass save (or a slow preceding operation on
    // another base) leaving `last` stale (>20s old), while preserving the mid-poll
    // `polled[id]`. A follow-up pass must NOT re-poll early.
    during["last"] = json!(old);
    std::fs::write(&state_path, during.to_string()).unwrap();
    let out = env
        .cmd(&env.repo)
        .env("HALL_GH", &gh)
        .args(["--json", "daemon", "run", "--once", "--only", "merger"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        calls(&gh).matches("merge-async/abc").count(),
        1,
        "follow-up pass with stale last must not re-poll early"
    );
}

#[test]
fn stack_submitting_recovery_refuses_retargeted_pr() {
    let env = Env::initialized();
    setup(&env);
    let gh = stack(&env);
    let (id, _, sha) = shipped(&env, &gh, 1, "a.rs");
    let d = gh.parent().unwrap();
    // Simulate crash/lost response on first PUT so `submitting: true` stays pending.
    std::fs::write(d.join("result"), "").unwrap();
    std::fs::write(d.join("refused"), "").unwrap();
    pass(&env, &gh);
    assert_eq!(calls(&gh).matches("PUT").count(), 1);
    assert_eq!(
        events(&env, &id, "pr_merge_requested")[0]["submitting"],
        true
    );
    // Before restart reconciliation, PR is retargeted on GitHub while head stays at `sha`.
    pr_with_base(&gh, 1, "MERGEABLE", &sha, "unapproved-pr", "", json!([]));
    std::fs::remove_file(d.join("refused")).unwrap();
    result(&gh, "pending", "working");
    // Restart reconciliation (`poll_merge` -> `async_merge`) must refuse the repeat PUT
    // and hold the item `merge_failed`.
    pass(&env, &gh);
    assert_eq!(calls(&gh).matches("PUT").count(), 1);
    let held = events(&env, &id, "held");
    assert_eq!(held.len(), 1);
    assert_eq!(held[0]["kind"], "merge_failed");
    assert!(
        held[0]["reason"]
            .as_str()
            .unwrap()
            .contains("unapproved-pr"),
        "{held:?}"
    );
    assert!(events(&env, &id, "pr_merged").is_empty());
}

#[test]
fn stack_preserves_non_default_github_host() {
    let env = Env::initialized();
    setup(&env);
    let gh = stack(&env);
    let (id, _, sha) = shipped(&env, &gh, 1, "a.rs");
    let ghe_url = "https://ghe.example.com/acme/app/pull/1";
    edit_journal(&env, &id, |v| {
        if v["pr_url"].is_string() {
            v["pr_url"] = json!(ghe_url);
        }
    });
    pass(&env, &gh);
    result(&gh, "merged", "done");
    pass(&env, &gh);
    let log = calls(&gh);
    let put = log.lines().find(|l| l.contains("PUT")).unwrap();
    let get = log.lines().find(|l| l.contains("merge-async/abc")).unwrap();
    assert!(put.contains("--hostname ghe.example.com"), "{put}");
    assert!(get.contains("--hostname ghe.example.com"), "{get}");
    assert_eq!(events(&env, &id, "pr_merged").len(), 1);
    assert_eq!(events(&env, &id, "pr_merged")[0]["sha"], sha);
}

#[test]
fn stack_accepted_same_head_409_and_enqueued_edge_cases() {
    let env = Env::initialized();
    setup(&env);
    let gh = stack(&env);
    let d = gh.parent().unwrap();

    // 1. `accepted` status on PUT and on GET poll.
    let (id1, _, sha1) = shipped(&env, &gh, 1, "a.rs");
    std::fs::write(
        d.join("result"),
        json!({"status": "accepted", "details": {"uuid": "acc-1"}}).to_string(),
    )
    .unwrap();
    pass(&env, &gh);
    assert!(events(&env, &id1, "pr_merged").is_empty());
    assert_eq!(status_of(&queue(&env, &gh), &id1)["status"], "merging");
    pass(&env, &gh);
    assert!(calls(&gh).contains("merge-async/acc-1"));
    assert!(events(&env, &id1, "pr_merged").is_empty());
    assert!(events(&env, &id1, "held").is_empty());
    result(&gh, "merged", "done");
    pass(&env, &gh);
    assert_eq!(events(&env, &id1, "pr_merged").len(), 1);
    assert_eq!(events(&env, &id1, "pr_merged")[0]["sha"], sha1);
    delivered(&env, &id1, 1);

    // 2. Same-head 409 on PUT reuses the existing UUID and finishes cleanly.
    let (id2, _, sha2) = shipped(&env, &gh, 2, "b.rs");
    std::fs::write(d.join("refused"), "").unwrap();
    std::fs::write(
        d.join("result"),
        json!({
            "status": "pending",
            "details": {"expected_head_sha": sha2, "uuid": "reuse-9"}
        })
        .to_string(),
    )
    .unwrap();
    pass(&env, &gh);
    assert!(events(&env, &id2, "held").is_empty());
    assert!(events(&env, &id2, "pr_merged").is_empty());
    std::fs::remove_file(d.join("refused")).unwrap();
    result(&gh, "merged", "done");
    pass(&env, &gh);
    assert!(calls(&gh).contains("merge-async/reuse-9"));
    assert_eq!(events(&env, &id2, "pr_merged").len(), 1);
    delivered(&env, &id2, 2);

    // 3. `enqueued` PR that stays OPEN waits without premature pr_merged, then times out.
    let (id3, _, sha3) = shipped(&env, &gh, 3, "c.rs");
    result(&gh, "enqueued", "queued");
    pass(&env, &gh);
    pr(&gh, 3, "UNKNOWN", &sha3, "", json!([]));
    pass(&env, &gh);
    assert!(events(&env, &id3, "pr_merged").is_empty());
    assert!(events(&env, &id3, "held").is_empty());
    edit_journal(&env, &id3, |v| {
        if v["event"] == "pr_merge_requested" {
            v["t"] = json!(jiff::Timestamp::now() - jiff::SignedDuration::from_mins(11));
        }
    });
    pass(&env, &gh);
    assert_eq!(events(&env, &id3, "held")[0]["kind"], "merge_failed");
    assert!(events(&env, &id3, "pr_merged").is_empty());

    // 4. `enqueued` PR whose head changes holds merge_failed and never records pr_merged.
    let (id4, _, _) = shipped(&env, &gh, 4, "d.rs");
    result(&gh, "enqueued", "queued");
    pass(&env, &gh);
    std::fs::write(
        d.join("pr-4.json"),
        json!({"state":"MERGED","headRefOid":"different-head","mergeable":"UNKNOWN","baseRefName":"main"}).to_string(),
    )
    .unwrap();
    pass(&env, &gh);
    assert_eq!(events(&env, &id4, "held")[0]["kind"], "merge_failed");
    assert!(events(&env, &id4, "pr_merged").is_empty());

    // 5. `enqueued` PR that closes holds merge_failed and never records pr_merged.
    let (id5, _, sha5) = shipped(&env, &gh, 5, "e.rs");
    result(&gh, "enqueued", "queued");
    pass(&env, &gh);
    std::fs::write(
        d.join("pr-5.json"),
        json!({"state":"CLOSED","headRefOid":sha5,"mergeable":"UNKNOWN","baseRefName":"main"})
            .to_string(),
    )
    .unwrap();
    pass(&env, &gh);
    assert_eq!(events(&env, &id5, "held")[0]["kind"], "merge_failed");
    assert!(events(&env, &id5, "pr_merged").is_empty());
}

/// One pass of the merger, as the daemon runs it. Forgets when it last
/// looked, so every pass looks; keeps the rest of its state.
fn pass(env: &Env, gh: &Path) -> Value {
    let state = env.repo.join(".git/hallmark/merger.json");
    if let Ok(text) = std::fs::read_to_string(&state) {
        let mut v: Value = serde_json::from_str(&text).unwrap();
        v.as_object_mut().unwrap().remove("last");
        v.as_object_mut().unwrap().remove("polled");
        std::fs::write(&state, v.to_string()).unwrap();
    }
    let out = env
        .cmd(&env.repo)
        .env("HALL_GH", gh)
        .args(["--json", "daemon", "run", "--once", "--only", "merger"])
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    v["steps"][0].clone()
}

fn queue(env: &Env, gh: &Path) -> Value {
    let out = env
        .cmd(&env.repo)
        .env("HALL_GH", gh)
        .args(["--json", "queue"])
        .output()
        .unwrap();
    serde_json::from_slice(&out.stdout).unwrap()
}

/// A remote that has `main`, and the merger on.
fn setup(env: &Env) {
    bare_remote(env);
    git(&env.repo, &["push", "-q", "origin", "main"]);
    set_config(env, "merge.mode", "\"auto\"");
}

/// A hallmarked item that changes `file`, shipped as PR `n` with green CI.
fn shipped(env: &Env, gh: &Path, n: u64, file: &str) -> (String, PathBuf, String) {
    shipped_files(env, gh, n, &[file])
}

/// A hallmarked item that changes each of `files`, shipped as PR `n` with
/// green CI.
fn shipped_files(env: &Env, gh: &Path, n: u64, files: &[&str]) -> (String, PathBuf, String) {
    shipped_ci(env, gh, n, files, true)
}

/// Like `shipped_files`, with CI green or not yet reported.
fn shipped_ci(env: &Env, gh: &Path, n: u64, files: &[&str], ci: bool) -> (String, PathBuf, String) {
    let (id, wt) = env.new_item(&format!("Change {}", files.join(" and ")));
    for file in files {
        commit_file(&wt, file, &format!("// {file}\n"));
    }
    assert_eq!(env.hall(&wt, &["ready"]).code, 0);
    let sha = git(&wt, &["rev-parse", "HEAD"]);
    approve(env, &id, &wt, 1, vec![], counts(0, 0, 0, 0));
    let branch = git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
    git(&wt, &["push", "-q", "origin", &branch]);
    append(
        env,
        &id,
        "shipper",
        Body::Shipped {
            sha: sha.clone(),
            pr_url: Some(url(n)),
        },
    );
    if ci {
        green(env, &id, n);
    }
    pr(gh, n, "MERGEABLE", &sha, "", json!([]));
    (id, wt, sha)
}

fn green(env: &Env, id: &str, n: u64) {
    append(
        env,
        id,
        "ci",
        Body::PrChecks {
            pr_url: url(n),
            passed: true,
            failing: vec![],
            ended: None,
            not_started: None,
        },
    );
}

fn delivered(env: &Env, id: &str, n: u64) {
    append(
        env,
        id,
        "delivery",
        Body::Delivered {
            pr_url: url(n),
            outcome: "merged".into(),
        },
    );
}

fn status_of<'a>(q: &'a Value, id: &str) -> &'a Value {
    q["queue"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["item"] == id)
        .unwrap_or_else(|| panic!("{id} not in {q}"))
}

#[test]
fn off_by_default_it_never_merges_but_the_queue_still_reads() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    bare_remote(&env);
    git(&env.repo, &["push", "-q", "origin", "main"]);
    let (id, _, _) = shipped(&env, &gh, 1, "a.rs");

    assert_eq!(pass(&env, &gh)["progress"], "idle");
    assert!(calls(&gh).is_empty(), "{}", calls(&gh));

    let q = queue(&env, &gh);
    assert_eq!(q["mode"], "off");
    assert_eq!(status_of(&q, &id)["status"], "ready");
    assert!(q["next"].to_string().contains("merge.mode auto"), "{q}");
    assert!(events(&env, &id, "pr_merged").is_empty());
}

#[test]
fn a_ready_pr_merges_with_the_configured_command_and_waits_for_delivery() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (id, _, sha) = shipped(&env, &gh, 1, "a.rs");

    let step = pass(&env, &gh);
    assert!(step["what"].as_str().unwrap().contains("merged"), "{step}");
    assert!(
        calls(&gh).contains(&format!(
            "pr merge {} --squash --match-head-commit {sha}",
            url(1)
        )),
        "{}",
        calls(&gh)
    );
    let merged = events(&env, &id, "pr_merged");
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0]["sha"], sha.as_str());
    assert_eq!(merged[0]["actor"], "merger");
    // Merging is not delivering: the watch records that.
    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &id)["status"], "merging");
    let s = env.hall(&env.repo, &["status", &id]);
    assert!(s.stdout.contains("Merging"), "{}", s.stdout);
    // Never twice.
    pass(&env, &gh);
    assert!(!calls(&gh).contains("merge-async"));
    assert_eq!(events(&env, &id, "pr_merged").len(), 1);
}

#[test]
fn oldest_first_and_one_at_a_time_per_base() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (second, _, _) = shipped(&env, &gh, 2, "b.rs");
    let (first, _, _) = shipped(&env, &gh, 1, "a.rs");

    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &first)["position"], 1);
    assert_eq!(status_of(&q, &first)["status"], "ready");
    assert_eq!(status_of(&q, &second)["status"], "queued");

    pass(&env, &gh);
    assert_eq!(events(&env, &first, "pr_merged").len(), 1);
    assert!(events(&env, &second, "pr_merged").is_empty());
    // Until the first is delivered, nothing else on main merges.
    pass(&env, &gh);
    assert!(events(&env, &second, "pr_merged").is_empty());
    delivered(&env, &first, 1);
    pass(&env, &gh);
    assert_eq!(events(&env, &second, "pr_merged").len(), 1);
}

#[test]
fn a_pr_waits_for_the_one_it_depends_on() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (older, _, sha) = shipped(&env, &gh, 1, "a.rs");
    pr(
        &gh,
        1,
        "MERGEABLE",
        &sha,
        "## Why\n\nDepends on #2.",
        json!([]),
    );
    let (newer, _, _) = shipped(&env, &gh, 2, "b.rs");

    let q = queue(&env, &gh);
    let e = status_of(&q, &older);
    assert_eq!(e["status"], "waits_for");
    assert_eq!(e["waits_for"][0], url(2).as_str());
    assert_eq!(status_of(&q, &newer)["status"], "ready");

    pass(&env, &gh);
    assert_eq!(events(&env, &newer, "pr_merged").len(), 1);
    assert!(events(&env, &older, "pr_merged").is_empty());
    // A dependency that isn't one of ours is asked of GitHub.
    pr(&gh, 1, "MERGEABLE", &sha, "Blocked by #9", json!([]));
    std::fs::write(gh.parent().unwrap().join("state-9.txt"), "OPEN").unwrap();
    delivered(&env, &newer, 2);
    pass(&env, &gh);
    assert!(events(&env, &older, "pr_merged").is_empty());
    std::fs::write(gh.parent().unwrap().join("state-9.txt"), "MERGED").unwrap();
    pass(&env, &gh);
    assert_eq!(events(&env, &older, "pr_merged").len(), 1);
}

#[test]
fn an_older_pr_depending_on_a_newer_one_sharing_a_file_does_not_deadlock() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (first, _, sha) = shipped(&env, &gh, 1, "a.rs");
    pr(
        &gh,
        1,
        "MERGEABLE",
        &sha,
        "## Why\n\nDepends on #3.",
        json!([]),
    );
    let (second, _, _) = shipped(&env, &gh, 2, "a.rs");
    let (third, _, _) = shipped(&env, &gh, 3, "a.rs");

    let q = queue(&env, &gh);
    // The walk is dependency-first, then oldest: #2, #3, then #1.
    assert_eq!(status_of(&q, &second)["status"], "ready");
    assert_eq!(status_of(&q, &third)["status"], "waits_for");
    assert_eq!(status_of(&q, &first)["status"], "waits_for");

    pass(&env, &gh);
    assert_eq!(events(&env, &second, "pr_merged").len(), 1);
    assert!(events(&env, &first, "pr_merged").is_empty());
    assert!(events(&env, &third, "pr_merged").is_empty());

    // Then the one it depends on, and at last the oldest.
    delivered(&env, &second, 2);
    pass(&env, &gh);
    assert_eq!(events(&env, &third, "pr_merged").len(), 1);
    assert!(events(&env, &first, "pr_merged").is_empty());
    delivered(&env, &third, 3);
    pass(&env, &gh);
    assert_eq!(events(&env, &first, "pr_merged").len(), 1);
}

#[test]
fn behind_on_its_own_files_it_is_rebased_first_otherwise_it_merges() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (id, _, _) = shipped(&env, &gh, 1, "a.rs");
    // A release commit on main touches files the PR doesn't: still fresh.
    commit_file(&env.repo, "CHANGELOG.md", "## 0.2.0\n");
    git(&env.repo, &["push", "-q", "origin", "main"]);
    assert_eq!(status_of(&queue(&env, &gh), &id)["status"], "ready");

    // Main changes a.rs too: the PR goes back for a rebase, never merges.
    commit_file(&env.repo, "a.rs", "// main's a.rs\n");
    git(&env.repo, &["push", "-q", "origin", "main"]);
    let step = pass(&env, &gh);
    assert!(
        step["what"].as_str().unwrap().contains("reopened"),
        "{step}"
    );
    assert!(events(&env, &id, "pr_merged").is_empty());
    assert_eq!(state(&env, &id), "development");
    let req = events(&env, &id, "rebase_requested");
    assert_eq!(req.len(), 1);
    assert_eq!(req[0]["actor"], "merger");
    assert_eq!(req[0]["files"], json!(["a.rs"]));
    assert_eq!(events(&env, &id, "reopened")[0]["actor"], "merger");
}

#[test]
fn ci_must_pass_at_the_shipped_head_unless_it_is_not_required() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (id, _, sha) = shipped(&env, &gh, 1, "a.rs");
    // Shipped again (an update) after the green run: that run is stale.
    append(
        &env,
        &id,
        "shipper",
        Body::Shipped {
            sha: sha.clone(),
            pr_url: Some(url(1)),
        },
    );
    assert_eq!(status_of(&queue(&env, &gh), &id)["status"], "ci_pending");
    pass(&env, &gh);
    assert!(events(&env, &id, "pr_merged").is_empty());

    append(
        &env,
        &id,
        "ci",
        Body::PrChecks {
            pr_url: url(1),
            passed: false,
            failing: vec![hallmark::event::FailingCheck {
                name: "test (windows-latest)".into(),
                link: None,
            }],
            ended: None,
            not_started: None,
        },
    );
    let e = queue(&env, &gh);
    assert_eq!(status_of(&e, &id)["status"], "ci_red");
    // No GitHub call for a PR whose CI failed. (One whose CI hasn't
    // reported costs one: a conflict would keep its CI from ever running.)
    std::fs::remove_file(gh.parent().unwrap().join("calls.log")).unwrap();
    pass(&env, &gh);
    assert!(!calls(&gh).contains("pr view"), "{}", calls(&gh));

    set_config(&env, "merge.require_ci", "false");
    let q = queue(&env, &gh);
    assert_eq!(q["require_ci"], false);
    assert_eq!(status_of(&q, &id)["status"], "ready");
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "pr_merged").len(), 1);
}

#[test]
fn github_must_agree_and_nobody_may_have_asked_for_changes() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (id, _, sha) = shipped(&env, &gh, 1, "a.rs");

    pr(&gh, 1, "UNKNOWN", &sha, "", json!([]));
    assert_eq!(status_of(&queue(&env, &gh), &id)["status"], "unknown");
    pr(&gh, 1, "CONFLICTING", &sha, "", json!([]));
    assert_eq!(status_of(&queue(&env, &gh), &id)["status"], "conflicting");
    pr(&gh, 1, "MERGEABLE", "0000000deadbeef", "", json!([]));
    assert_eq!(status_of(&queue(&env, &gh), &id)["status"], "not_ours");
    let review =
        |who: &str, state: &str| json!({"author": {"login": who}, "state": state, "body": ""});
    pr(
        &gh,
        1,
        "MERGEABLE",
        &sha,
        "",
        json!([review("ana", "CHANGES_REQUESTED")]),
    );
    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &id)["status"], "changes_requested");
    pass(&env, &gh);
    assert!(events(&env, &id, "pr_merged").is_empty());

    pr(
        &gh,
        1,
        "MERGEABLE",
        &sha,
        "",
        json!([
            review("ana", "CHANGES_REQUESTED"),
            review("ana", "APPROVED")
        ]),
    );
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "pr_merged").len(), 1);
}

#[test]
fn a_lit_path_waits_for_a_person_and_retry_lets_it_merge() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.lit", "[\"deploy/\", \"*.yml\"]");
    let (lit, _, _) = shipped(&env, &gh, 1, "release.yml");
    let (plain, _, _) = shipped(&env, &gh, 2, "b.rs");

    let step = pass(&env, &gh);
    let what = step["what"].as_str().unwrap();
    assert!(what.contains("held (lit)"), "{step}");
    // A lit PR doesn't hold up the rest.
    assert_eq!(events(&env, &plain, "pr_merged").len(), 1);
    assert!(events(&env, &lit, "pr_merged").is_empty());
    let held = events(&env, &lit, "held");
    assert_eq!(held[0]["kind"], "lit");
    assert!(
        held[0]["reason"].as_str().unwrap().contains("release.yml"),
        "{held:?}"
    );
    let inbox = env.hall(&env.repo, &["inbox"]);
    let entries = inbox.json["entries"].to_string();
    assert!(entries.contains("\"lit\""), "{}", inbox.stdout);

    delivered(&env, &plain, 2);
    pass(&env, &gh);
    assert!(events(&env, &lit, "pr_merged").is_empty());
    let r = env.hall(&env.repo, &["retry", &lit, "--reason", "read the workflow"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    pass(&env, &gh);
    assert_eq!(events(&env, &lit, "pr_merged").len(), 1);
}

/// Members' approving reviews of the commit `oid`.
fn approved_by(who: &[&str], oid: &str) -> Value {
    json!(
        who.iter()
            .map(|w| json!({
                "author": {"login": w},
                "state": "APPROVED",
                "authorAssociation": "MEMBER",
                "commit": {"oid": oid}
            }))
            .collect::<Vec<_>>()
    )
}

#[test]
fn a_tiered_path_waits_for_peoples_approvals_and_counts_yours_as_one() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.one_approval", "[\"charge.rs\"]");
    set_config(&env, "merge.two_approvals", "[\"setup.sh\"]");
    let (one, _, sha1) = shipped(&env, &gh, 1, "charge.rs");
    let (two, _, sha2) = shipped(&env, &gh, 2, "setup.sh");
    let (plain, _, _) = shipped(&env, &gh, 3, "b.rs");

    let step = pass(&env, &gh);
    assert_eq!(events(&env, &plain, "pr_merged").len(), 1, "{step}");
    for id in [&one, &two] {
        assert!(events(&env, id, "pr_merged").is_empty());
        assert_eq!(events(&env, id, "held")[0]["kind"], "lit");
    }
    let r1 = events(&env, &one, "held")[0]["reason"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        r1.contains("needs 1 approval from people (has 0): touches charge.rs"),
        "{r1}"
    );
    let r2 = events(&env, &two, "held")[0]["reason"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        r2.contains("needs 2 approvals from people (has 0): touches setup.sh"),
        "{r2}"
    );
    // A bot's approval counts for nothing; your retry counts as one.
    delivered(&env, &plain, 3);
    pr(
        &gh,
        1,
        "MERGEABLE",
        &sha1,
        "",
        json!([{"author": {"login": "lint[bot]"}, "state": "APPROVED"}]),
    );
    pass(&env, &gh);
    assert!(events(&env, &one, "pr_merged").is_empty());
    let r = env.hall(
        &env.repo,
        &["retry", &one, "--reason", "looked at the charge path"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    pass(&env, &gh);
    assert_eq!(
        events(&env, &one, "pr_merged").len(),
        1,
        "your retry is the one approval"
    );
    delivered(&env, &one, 1);

    // Two approvals: one person on GitHub plus yours.
    pr(&gh, 2, "MERGEABLE", &sha2, "", approved_by(&["ana"], &sha2));
    pass(&env, &gh);
    assert!(events(&env, &two, "pr_merged").is_empty());
    // The queue says what it still needs; the hold's reason is from when
    // it was first asked.
    let q = queue(&env, &gh);
    let row = status_of(&q, &two);
    assert_eq!(row["status"], "lit");
    assert!(
        row["why"]
            .as_str()
            .unwrap()
            .contains("needs 2 approvals from people (has 1: ana)"),
        "{row}"
    );
    let r = env.hall(&env.repo, &["retry", &two, "--reason", "read it"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    pass(&env, &gh);
    assert_eq!(events(&env, &two, "pr_merged").len(), 1);
}

#[test]
fn a_pr_waiting_for_approvals_that_falls_behind_is_rebased_not_stranded() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.one_approval", "[\"charge.rs\"]");
    let (id, _, _) = shipped_files(&env, &gh, 1, &["charge.rs", "lib.rs"]);
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "held")[0]["kind"], "lit");
    // Main changes lib.rs, which the waiting PR also touches.
    commit_file(&env.repo, "lib.rs", "// main's lib.rs\n");
    git(&env.repo, &["push", "-q", "origin", "main"]);
    let step = pass(&env, &gh);
    assert!(
        step["what"].as_str().unwrap().contains("reopened"),
        "{step}"
    );
    assert_eq!(state(&env, &id), "development");
    let rel = events(&env, &id, "released");
    assert_eq!(rel[0]["actor"], "merger");
    let status = env.hall(&env.repo, &["status", &id]);
    assert!(
        status.json.get("hold").is_none_or(|h| h.is_null()),
        "{}",
        status.stdout
    );
}

#[test]
fn queueing_never_writes_to_a_journal_of_a_pr_that_waits_for_approvals() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.two_approvals", "[\"setup.sh\"]");
    let (id, _, sha) = shipped(&env, &gh, 1, "setup.sh");
    pass(&env, &gh);
    pr(
        &gh,
        1,
        "MERGEABLE",
        &sha,
        "",
        approved_by(&["ana", "bob"], &sha),
    );
    let before = events(&env, &id, "released").len();
    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &id)["status"], "ready");
    assert_eq!(events(&env, &id, "released").len(), before);
}

#[test]
fn the_reviewer_can_ask_for_a_person_on_any_change() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    // The approving review asked for a person (ADR 0063), before the ship.
    let (id, wt) = env.new_item("Change updater.rs");
    commit_file(&wt, "updater.rs", "// updater\n");
    assert_eq!(env.hall(&wt, &["ready"]).code, 0);
    let sha = git(&wt, &["rev-parse", "HEAD"]);
    append(&env, &id, "assayer", checks(&sha, 1, true, vec![]));
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    let mv = hallmark::findings::ModelVerdict {
        summary: "Fine, but a person should look.".into(),
        findings: vec![],
        prior: vec![],
        learnings: vec![],
        needs_person: Some("it changes what the auto-updater downloads".into()),
    };
    hallmark::assayer::record_verdict(
        &repo,
        id.parse().unwrap(),
        &sha,
        &mv,
        "assayer",
        None,
        None,
        None,
    )
    .unwrap();
    let branch = git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
    git(&wt, &["push", "-q", "origin", &branch]);
    append(
        &env,
        &id,
        "shipper",
        Body::Shipped {
            sha: sha.clone(),
            pr_url: Some(url(1)),
        },
    );
    green(&env, &id, 1);
    pr(&gh, 1, "MERGEABLE", &sha, "", json!([]));
    let status = env.hall(&env.repo, &["status", &id]);
    assert_eq!(
        status.json["needs_person"],
        "it changes what the auto-updater downloads"
    );

    pass(&env, &gh);
    assert!(events(&env, &id, "pr_merged").is_empty());
    let reason = events(&env, &id, "held")[0]["reason"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        reason.contains("needs 1 approval from people (has 0); the reviewer asked for a person: it changes what the auto-updater downloads"),
        "{reason}"
    );
    // An approval of an earlier head, and one from a stranger, don't count.
    let stale = approved_by(&["ana"], "0000000000000000000000000000000000000000");
    let mut stranger = approved_by(&["eve"], &sha);
    stranger[0]["authorAssociation"] = json!("NONE");
    let mut both = stale.as_array().unwrap().clone();
    both.extend(stranger.as_array().unwrap().clone());
    pr(&gh, 1, "MERGEABLE", &sha, "", json!(both));
    pass(&env, &gh);
    assert!(events(&env, &id, "pr_merged").is_empty());
    // A member's approval of this head lifts the wait; `hall queue` only
    // reads, and the merger's release is not your approval.
    pr(
        &gh,
        1,
        "MERGEABLE",
        &sha,
        "",
        approved_by(&["ana", "lint[bot]"], &sha),
    );
    let q = queue(&env, &gh);
    assert!(events(&env, &id, "released").is_empty());
    // Under `hold` the request was waited for, not merely noted.
    let why = status_of(&q, &id)["why"].as_str().unwrap().to_string();
    assert!(!why.contains("noted"), "{why}");
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "pr_merged").len(), 1);
}

#[test]
fn needs_person_note_still_holds_a_tiered_path() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.needs_person", "\"note\"");
    set_config(&env, "merge.one_approval", "[\"charge.rs\"]");
    let (id, wt) = env.new_item("Change charge.rs");
    commit_file(&wt, "charge.rs", "// charge\n");
    assert_eq!(env.hall(&wt, &["ready"]).code, 0);
    let sha = git(&wt, &["rev-parse", "HEAD"]);
    append(&env, &id, "assayer", checks(&sha, 1, true, vec![]));
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    let mv = hallmark::findings::ModelVerdict {
        summary: "Fine, but a person should look.".into(),
        findings: vec![],
        prior: vec![],
        learnings: vec![],
        needs_person: Some("it changes billing".into()),
    };
    hallmark::assayer::record_verdict(
        &repo,
        id.parse().unwrap(),
        &sha,
        &mv,
        "assayer",
        None,
        None,
        None,
    )
    .unwrap();
    let branch = git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
    git(&wt, &["push", "-q", "origin", &branch]);
    append(
        &env,
        &id,
        "shipper",
        Body::Shipped {
            sha: sha.clone(),
            pr_url: Some(url(1)),
        },
    );
    green(&env, &id, 1);
    pr(&gh, 1, "MERGEABLE", &sha, "", json!([]));

    pass(&env, &gh);
    assert!(events(&env, &id, "pr_merged").is_empty());
    let held = events(&env, &id, "held");
    assert_eq!(held[0]["kind"], "lit");
    assert!(
        held[0]["reason"]
            .as_str()
            .unwrap()
            .contains("needs 1 approval from people (has 0)"),
        "{held:?}"
    );
    pr(&gh, 1, "MERGEABLE", &sha, "", approved_by(&["ana"], &sha));
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "pr_merged").len(), 1);
}

#[test]
fn needs_person_note_merges_with_the_request_written_down() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (id, wt) = env.new_item("Change updater.rs");
    commit_file(&wt, "updater.rs", "// updater\n");
    assert_eq!(env.hall(&wt, &["ready"]).code, 0);
    let sha = git(&wt, &["rev-parse", "HEAD"]);
    append(&env, &id, "assayer", checks(&sha, 1, true, vec![]));
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    let mv = hallmark::findings::ModelVerdict {
        summary: "Fine, but a person should look.".into(),
        findings: vec![],
        prior: vec![],
        learnings: vec![],
        needs_person: Some("it changes what the auto-updater downloads".into()),
    };
    hallmark::assayer::record_verdict(
        &repo,
        id.parse().unwrap(),
        &sha,
        &mv,
        "assayer",
        None,
        None,
        None,
    )
    .unwrap();
    let branch = git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
    git(&wt, &["push", "-q", "origin", &branch]);
    append(
        &env,
        &id,
        "shipper",
        Body::Shipped {
            sha: sha.clone(),
            pr_url: Some(url(1)),
        },
    );
    green(&env, &id, 1);
    pr(&gh, 1, "MERGEABLE", &sha, "", json!([]));

    // Held under the default, as ADR 0063 has it.
    pass(&env, &gh);
    assert!(events(&env, &id, "pr_merged").is_empty());
    assert_eq!(events(&env, &id, "held").len(), 1);

    // With `note` (ADR 0072) the wait no longer applies: the queue says
    // what the reviewer asked, and the next pass lifts the wait and merges.
    set_config(&env, "merge.needs_person", "\"note\"");
    let q = queue(&env, &gh);
    let row = status_of(&q, &id);
    assert_eq!(row["status"], "ready", "{q}");
    assert!(
        row["why"]
            .as_str()
            .unwrap()
            .contains("noted and not held: it changes what the auto-updater downloads"),
        "{row}"
    );
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "pr_merged").len(), 1);
}

#[test]
fn a_failed_merge_is_held_for_you_and_retry_tries_again() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (id, _, _) = shipped(&env, &gh, 1, "a.rs");
    let fails = gh.parent().unwrap().join("merge-fails");
    std::fs::write(&fails, "").unwrap();

    let step = pass(&env, &gh);
    assert!(!calls(&gh).contains("merge-async"));
    assert!(
        step["what"].as_str().unwrap().contains("merge_failed"),
        "{step}"
    );
    let held = events(&env, &id, "held");
    assert_eq!(held[0]["kind"], "merge_failed");
    assert!(
        held[0]["reason"]
            .as_str()
            .unwrap()
            .contains("Base branch was modified"),
        "{held:?}"
    );
    assert!(events(&env, &id, "pr_merged").is_empty());
    // Held: not tried again on its own.
    pass(&env, &gh);
    assert_eq!(calls(&gh).matches("pr merge").count(), 1);
    let inbox = env.hall(&env.repo, &["inbox"]);
    assert!(
        inbox.json["entries"].to_string().contains("merge_failed"),
        "{}",
        inbox.stdout
    );

    std::fs::remove_file(&fails).unwrap();
    assert_eq!(
        env.hall(&env.repo, &["retry", &id, "--reason", "base settled"])
            .code,
        0
    );
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "pr_merged").len(), 1);
}

/// One pass of the delivery watch, every PR due.
fn watch(env: &Env, gh: &Path) -> Value {
    let _ = std::fs::remove_file(env.repo.join(".git/hallmark/delivery-watch.json"));
    let out = env
        .cmd(&env.repo)
        .env("HALL_GH", gh)
        .args(["--json", "daemon", "run", "--once", "--only"])
        .arg("delivery-watch")
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    v["steps"][0].clone()
}

/// PR `n` of a new item, held because its merge command failed.
fn merge_failed(env: &Env, gh: &Path, n: u64, file: &str) -> (String, PathBuf, String) {
    let shipped = shipped(env, gh, n, file);
    let fails = gh.parent().unwrap().join("merge-fails");
    std::fs::write(&fails, "").unwrap();
    pass(env, gh);
    std::fs::remove_file(&fails).unwrap();
    assert_eq!(events(env, &shipped.0, "held")[0]["kind"], "merge_failed");
    shipped
}

/// What `hall queue`, `hall status` and the inbox say about a held item,
/// after checking that each still says its hold.
fn held_says(env: &Env, gh: &Path, id: &str) -> [String; 3] {
    let q = queue(env, gh);
    let e = status_of(&q, id);
    assert_eq!(e["status"], "held", "{e}");
    let inbox = env.hall(&env.repo, &["inbox"]).json;
    let mine: Vec<&Value> = inbox["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["item"] == id)
        .collect();
    assert_eq!(mine.len(), 1, "{inbox}");
    assert_eq!(mine[0]["kind"], "merge_failed");
    let status = env.hall(&env.repo, &["status", id]);
    assert_eq!(status.json["hold"]["kind"], "merge_failed");
    assert_eq!(
        status.json["hold"]["reason"],
        events(env, id, "held")[0]["reason"]
    );
    let doing = status.json["now"]["doing"].as_str().unwrap().to_string();
    let why = e["why"].as_str().unwrap().to_string();
    for s in [&why, &doing] {
        assert!(s.contains("merge_failed"), "{s}");
    }
    let says = [why, doing, mine[0]["text"].as_str().unwrap().to_string()];
    for s in &says {
        assert!(s.contains("Base branch was modified"), "{s}");
    }
    says
}

const CONFLICT: &str = "its PR conflicts with its base, main";

#[test]
fn a_held_pr_that_starts_to_conflict_says_so_and_stays_held() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (id, _, sha) = merge_failed(&env, &gh, 1, "a.rs");

    // Mergeable, or not known yet: only the hold.
    for word in ["MERGEABLE", "UNKNOWN"] {
        pr(&gh, 1, word, &sha, "", json!([]));
        assert_eq!(watch(&env, &gh)["progress"], "idle", "{word}");
        for s in held_says(&env, &gh, &id) {
            assert!(!s.contains("conflict"), "{word}: {s}");
        }
    }
    assert!(events(&env, &id, "pr_conflict").is_empty());

    // It conflicts: said once, next to the hold.
    pr(&gh, 1, "CONFLICTING", &sha, "", json!([]));
    let step = watch(&env, &gh);
    assert!(
        step["what"].as_str().unwrap().contains("conflicts with"),
        "{step}"
    );
    let inbox = hallmark::commands::status::inbox(
        &env.repo,
        hallmark::cli::InboxArgs {
            entry: None,
            dismiss: false,
            clear: false,
            all: false,
            notices: false,
        },
    )
    .unwrap();
    assert!(inbox.text.contains(CONFLICT), "{}", inbox.text);
    let status =
        hallmark::commands::status::status(&env.repo, Some(&id), false, false, false).unwrap();
    let queued = hallmark::commands::queue::queue(&env.repo).unwrap();
    let replies = json!({
        "status": status.value,
        "queue": queued.value,
        "inbox": inbox.value,
    });
    insta::assert_json_snapshot!("held_conflict", replies, {
        ".status.hold.hall_version" => "[version]",
        ".status.recent[].hall_version" => "[version]",
        ".status.created_at" => "[time]",
        ".status.state_since" => "[time]",
        ".status.hold.since" => "[time]",
        ".status.now.since" => "[time]",
        ".status.now.elapsed" => "[age]",
        ".status.recent[].t" => "[time]",
        ".status.recent[].sha" => "[sha]",
        ".status.sha" => "[sha]",
        ".status.hallmark" => "[sha]",
        ".status.worktree" => "[worktree]",
        ".inbox.entries[].since" => "[time]",
    });
    let mut text = status
        .text
        .replace(&sha[..7], "[sha]")
        .replace(status.value["worktree"].as_str().unwrap(), "[worktree]")
        .replace(status.value["now"]["elapsed"].as_str().unwrap(), "[age]");
    for event in status.value["recent"].as_array().unwrap() {
        let t: jiff::Timestamp = event["t"].as_str().unwrap().parse().unwrap();
        text = text.replace(&t.strftime("%m-%d %H:%M").to_string(), "[time]");
    }
    let age = inbox
        .text
        .lines()
        .nth(2)
        .unwrap()
        .rsplit_once("  ")
        .unwrap()
        .1;
    let waiting = inbox.text.replace(&format!("  {age}\n"), "  [age]\n");
    insta::assert_snapshot!(
        "held_conflict_text",
        format!("{text}\n{}\n{waiting}", queued.text)
    );
    let notify = || {
        let result = env.hall(&env.repo, &["daemon", "run", "--once", "--only", "notify"]);
        assert_eq!(result.code, 0, "{}", result.stdout);
    };
    notify();
    assert_eq!(events(&env, &id, "notified").len(), 1);
    let journal = env.journal(&id).len();
    for word in ["CONFLICTING", "UNKNOWN", "CONFLICTING"] {
        pr(&gh, 1, word, &sha, "", json!([]));
        assert_eq!(watch(&env, &gh)["progress"], "idle", "{word}");
        for s in held_says(&env, &gh, &id) {
            assert!(s.contains(CONFLICT), "{word}: {s}");
        }
        notify();
    }
    assert_eq!(env.journal(&id).len(), journal);

    // The merge queue neither reads it from GitHub nor acts on it.
    let before = calls(&gh);
    assert_eq!(pass(&env, &gh)["progress"], "idle");
    queue(&env, &gh);
    assert_eq!(calls(&gh), before);
    // And the watch reads it once a look, not more.
    watch(&env, &gh);
    assert_eq!(
        calls(&gh).lines().count(),
        before.lines().count() + 1,
        "{}",
        calls(&gh)
    );
    assert_eq!(env.journal(&id).len(), journal);
    assert_eq!(state(&env, &id), "closed");

    // GitHub says it merges cleanly again: the notice goes, the hold stays.
    pr(&gh, 1, "MERGEABLE", &sha, "", json!([]));
    watch(&env, &gh);
    for s in held_says(&env, &gh, &id) {
        assert!(!s.contains("conflict"), "{s}");
    }
    assert_eq!(events(&env, &id, "pr_conflict").len(), 2);
    assert!(events(&env, &id, "released").is_empty());
    assert!(events(&env, &id, "reopened").is_empty());
    assert_eq!(events(&env, &id, "held").len(), 1);

    pr(&gh, 1, "CONFLICTING", &sha, "", json!([]));
    watch(&env, &gh);
    delivered(&env, &id, 1);
    let status = env.hall(&env.repo, &["status", &id]);
    assert!(status.json.get("pr_conflicts").is_none());
    assert!(
        !status.json["now"]["doing"]
            .as_str()
            .unwrap()
            .contains(CONFLICT)
    );
}

#[test]
fn a_conflicting_pr_whose_hold_is_released_is_rebased_at_its_turn() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (id, _, sha) = merge_failed(&env, &gh, 2, "a.rs");
    pr(&gh, 2, "CONFLICTING", &sha, "", json!([]));
    watch(&env, &gh);
    let status = env.hall(&env.repo, &["status", &id]);
    assert_eq!(status.json["pr_conflicts"], true);
    // An older PR on the same file goes first.
    let (older, _, _) = shipped(&env, &gh, 1, "a.rs");

    let r = env.hall(&env.repo, &["retry", &id, "--reason", "try again"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let status = env.hall(&env.repo, &["status", &id]);
    assert!(status.json.get("pr_conflicts").is_none(), "{}", status.json);
    // Not held any more: the watch leaves the conflict to the queue.
    watch(&env, &gh);
    assert_eq!(events(&env, &id, "pr_conflict").len(), 1);
    pass(&env, &gh);
    assert_eq!(events(&env, &older, "pr_merged").len(), 1);
    assert_eq!(state(&env, &id), "closed");

    delivered(&env, &older, 1);
    pass(&env, &gh);
    assert_eq!(state(&env, &id), "development");
    let req = events(&env, &id, "rebase_requested");
    assert_eq!(req.len(), 1);
    assert_eq!(req[0]["actor"], "merger");
}

#[test]
fn a_conflicting_pr_waiting_for_approvals_says_both() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.one_approval", "[\"charge.rs\"]");
    let (id, _, sha) = shipped(&env, &gh, 1, "charge.rs");
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "held")[0]["kind"], "lit");
    pr(&gh, 1, "CONFLICTING", &sha, "", json!([]));

    let q = queue(&env, &gh);
    let why = status_of(&q, &id)["why"].as_str().unwrap();
    assert!(why.contains("held (lit): ready to merge, needs 1"), "{q}");
    assert!(why.contains("conflicts with origin/main"), "{q}");
    watch(&env, &gh);
    let doing = env.hall(&env.repo, &["status", &id]).json["now"]["doing"].to_string();
    assert!(
        doing.contains("(lit)") && doing.contains(CONFLICT),
        "{doing}"
    );

    pr(&gh, 1, "UNKNOWN", &sha, "", json!([]));
    let q = queue(&env, &gh);
    let why = status_of(&q, &id)["why"].as_str().unwrap();
    assert!(why.contains("held (lit)") && why.contains(CONFLICT), "{q}");
    assert!(events(&env, &id, "released").is_empty());
    assert!(events(&env, &id, "reopened").is_empty());

    std::fs::remove_file(gh.parent().unwrap().join("pr-1.json")).unwrap();
    let q = queue(&env, &gh);
    let row = status_of(&q, &id);
    assert_eq!(row["status"], "unreadable");
    let why = row["why"].as_str().unwrap();
    assert!(
        why.contains("held (lit): ready to merge, needs 1") && why.contains(CONFLICT),
        "{q}"
    );

    pr(&gh, 1, "MERGEABLE", &sha, "", json!([]));
    let q = queue(&env, &gh);
    let row = status_of(&q, &id);
    assert_eq!(row["status"], "lit", "{q}");
    let why = row["why"].as_str().unwrap();
    assert!(!why.contains("conflict"), "{q}");
    assert_eq!(why.matches("held (lit):").count(), 1, "{q}");

    pr(&gh, 1, "CONFLICTING", &sha, "", json!([]));
    for _ in 0..2 {
        pass(&env, &gh);
        assert_eq!(state(&env, &id), "closed");
        for kind in ["released", "reopened", "rebase_requested", "pr_merged"] {
            assert!(events(&env, &id, kind).is_empty(), "{kind}");
        }
    }
    assert_eq!(
        env.hall(&env.repo, &["retry", &id, "--reason", "approved"])
            .code,
        0
    );
    pass(&env, &gh);
    let req = events(&env, &id, "rebase_requested");
    let reason = req[0]["reason"].as_str().unwrap();
    assert!(reason.starts_with("conflicts with"), "{reason}");
}

#[test]
fn a_held_pr_with_a_different_base_is_unknown() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.one_approval", "[\"charge.rs\"]");
    let (id, _, sha) = shipped(&env, &gh, 1, "charge.rs");
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "held")[0]["kind"], "lit");
    let v = json!({
        "state": "OPEN",
        "mergeable": "CONFLICTING",
        "headRefOid": sha,
        "baseRefName": "release",
        "body": "",
        "reviews": []
    });
    std::fs::write(gh.parent().unwrap().join("pr-1.json"), v.to_string()).unwrap();

    let q = queue(&env, &gh);
    let row = status_of(&q, &id);
    assert_eq!(row["status"], "unknown", "{q}");
    let why = row["why"].as_str().unwrap();
    assert!(why.contains("GitHub reports base release"), "{q}");
    assert!(!why.contains("conflict"), "{q}");
}

#[test]
fn a_stacked_pr_waits_for_the_pr_below_it() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (lower, lower_wt, _) = shipped(&env, &gh, 1, "a.rs");
    let branch = git(&lower_wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
    // A follow-up stacked on the lower PR's branch.
    let (upper, _, _) = shipped(&env, &gh, 2, "b.rs");
    set_pr_base(&gh, 2, &branch);
    let p = hall(&env).item_events(upper.parse().unwrap());
    let text = std::fs::read_to_string(&p).unwrap();
    // Its journal says it was made on the lower branch.
    let mut lines: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    lines[0]["base"] = json!(branch);
    std::fs::write(
        &p,
        lines
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )
    .unwrap();
    assert_eq!(env.hall(&env.repo, &["reindex", "--force"]).code, 0);

    let q = queue(&env, &gh);
    let e = status_of(&q, &upper);
    assert_eq!(e["status"], "waits_for", "{q}");
    assert_eq!(e["waits_for"][0], url(1).as_str());
    assert_eq!(status_of(&q, &lower)["status"], "ready");
}

#[test]
fn a_pr_is_brought_up_to_date_once_at_its_turn_and_lanes_move_in_parallel() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (first, _, _) = shipped(&env, &gh, 1, "a.rs");
    let (other_lane, _, _) = shipped(&env, &gh, 2, "b.rs");
    let (same_file, _, _) = shipped(&env, &gh, 3, "a.rs");
    let (fresh, _, _) = shipped(&env, &gh, 4, "c.rs");
    // Main moves on both a.rs and b.rs.
    commit_file(&env.repo, "a.rs", "// main's a.rs\n");
    commit_file(&env.repo, "b.rs", "// main's b.rs\n");
    git(&env.repo, &["push", "-q", "origin", "main"]);

    // ADR 0050: the first PR on a.rs and the one on b.rs share nothing, so
    // both go back at once; the second PR on a.rs waits for the first to
    // merge, or that merge would make its rebase stale; the fresh one merges.
    pass(&env, &gh);
    assert_eq!(state(&env, &first), "development");
    assert_eq!(state(&env, &other_lane), "development");
    assert_eq!(state(&env, &same_file), "closed");
    assert!(events(&env, &same_file, "rebase_requested").is_empty());
    assert_eq!(events(&env, &fresh, "pr_merged").len(), 1);
    let q = queue(&env, &gh);
    let e = status_of(&q, &same_file);
    assert_eq!(e["status"], "waits_for", "{q}");
    assert_eq!(e["waits_for"], json!([url(1)]), "{q}");
    assert!(e["why"].as_str().unwrap().contains("#1 (a.rs)"), "{q}");
    // The ones sent back are in the queue, on their way.
    assert_eq!(status_of(&q, &first)["status"], "updating", "{q}");

    // Still waiting while the first is on its way back.
    delivered(&env, &fresh, 4);
    pass(&env, &gh);
    assert_eq!(state(&env, &same_file), "closed");

    // Once the first is gone (merged, or here dropped), its turn comes.
    assert_eq!(
        env.hall(&env.repo, &["drop", &first, "--reason", "superseded"])
            .code,
        0
    );
    pass(&env, &gh);
    assert_eq!(state(&env, &same_file), "development");
    assert_eq!(events(&env, &same_file, "rebase_requested").len(), 1);
}

#[test]
fn a_conflicting_pr_is_brought_up_to_date_at_its_turn() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (first, _, sha) = shipped(&env, &gh, 1, "a.rs");
    let (second, _, _) = shipped(&env, &gh, 2, "a.rs");
    pr(&gh, 1, "CONFLICTING", &sha, "", json!([]));

    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &first)["status"], "conflicting", "{q}");
    // The ready one on the same file goes after it, not around it.
    assert_eq!(status_of(&q, &second)["status"], "waits_for", "{q}");

    pass(&env, &gh);
    assert_eq!(state(&env, &first), "development");
    let req = events(&env, &first, "rebase_requested");
    assert_eq!(req[0]["actor"], "merger");
    assert!(events(&env, &second, "pr_merged").is_empty());
}

#[test]
fn a_pr_waiting_on_a_person_holds_up_nothing_behind_it() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (asked, _, sha) = shipped(&env, &gh, 1, "a.rs");
    let (next, _, _) = shipped(&env, &gh, 2, "a.rs");
    let review = json!([{"author": {"login": "ana"}, "state": "CHANGES_REQUESTED", "body": ""}]);
    pr(&gh, 1, "MERGEABLE", &sha, "", review);

    pass(&env, &gh);
    assert!(events(&env, &asked, "pr_merged").is_empty());
    assert_eq!(events(&env, &next, "pr_merged").len(), 1);
}

#[test]
fn a_restored_pr_keeps_its_green_ci() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (id, _, sha) = shipped(&env, &gh, 1, "a.rs");
    // CI went red, was reopened for a fix, and the re-run came back green:
    // the item is restored, with its own checks recorded just before.
    append(
        &env,
        &id,
        "delivery",
        Body::Restored {
            pr_url: url(1),
            sha,
            reason: "the re-run passed".into(),
        },
    );
    assert_eq!(status_of(&queue(&env, &gh), &id)["status"], "ready");
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "pr_merged").len(), 1);
}

#[test]
fn a_pr_blocked_by_an_issue_waits_until_the_issue_is_closed() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (id, _, sha) = shipped(&env, &gh, 1, "a.rs");
    pr(&gh, 1, "MERGEABLE", &sha, "Blocked by #10", json!([]));
    let issue = gh.parent().unwrap().join("issue-10.txt");
    std::fs::write(&issue, "OPEN").unwrap();

    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &id)["status"], "waits_for", "{q}");
    pass(&env, &gh);
    assert!(events(&env, &id, "pr_merged").is_empty());

    std::fs::write(&issue, "CLOSED").unwrap();
    assert_eq!(status_of(&queue(&env, &gh), &id)["status"], "ready");
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "pr_merged").len(), 1);
    assert!(
        calls(&gh).contains("issue view https://github.com/acme/app/issues/10"),
        "{}",
        calls(&gh)
    );
}

#[test]
fn a_dependency_named_by_a_commit_on_the_base_is_not_the_prs() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    git(
        &env.repo,
        &["commit", "--allow-empty", "-q", "-m", "Blocked by #9"],
    );
    git(&env.repo, &["push", "-q", "origin", "main"]);
    let (id, _, _) = shipped(&env, &gh, 1, "a.rs");
    std::fs::write(gh.parent().unwrap().join("state-9.txt"), "OPEN").unwrap();

    assert_eq!(status_of(&queue(&env, &gh), &id)["status"], "ready");
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "pr_merged").len(), 1);
}

#[test]
fn moving_a_file_out_of_a_lit_path_is_still_touching_it() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.lit", "[\"deploy/\"]");
    std::fs::create_dir_all(env.repo.join("deploy")).unwrap();
    commit_file(&env.repo, "deploy/x.yml", "name: deploy\n");
    git(&env.repo, &["push", "-q", "origin", "main"]);
    let (id, wt) = env.new_item("Move the workflow");
    git(&wt, &["mv", "deploy/x.yml", "x.yml"]);
    git(&wt, &["commit", "-q", "-m", "move the workflow"]);
    assert_eq!(env.hall(&wt, &["ready"]).code, 0);
    let sha = git(&wt, &["rev-parse", "HEAD"]);
    approve(&env, &id, &wt, 1, vec![], counts(0, 0, 0, 0));
    let branch = git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
    git(&wt, &["push", "-q", "origin", &branch]);
    append(
        &env,
        &id,
        "shipper",
        Body::Shipped {
            sha: sha.clone(),
            pr_url: Some(url(1)),
        },
    );
    green(&env, &id, 1);
    pr(&gh, 1, "MERGEABLE", &sha, "", json!([]));

    let step = pass(&env, &gh);
    let what = step["what"].as_str().unwrap();
    assert!(what.contains("held (lit)"), "{step}");
    assert!(events(&env, &id, "pr_merged").is_empty());
}

/// Rewrites an item's journal, `f` seeing each event.
fn edit_journal(env: &Env, id: &str, f: impl Fn(&mut Value)) {
    let p = hall(env).item_events(id.parse().unwrap());
    let text = std::fs::read_to_string(&p).unwrap();
    let lines: Vec<String> = text
        .lines()
        .map(|l| {
            let mut v: Value = serde_json::from_str(l).unwrap();
            f(&mut v);
            v.to_string()
        })
        .collect();
    std::fs::write(&p, lines.join("\n") + "\n").unwrap();
    assert_eq!(env.hall(&env.repo, &["reindex", "--force"]).code, 0);
}

/// Item `upper`, made on `lower`'s branch.
fn stack_on(env: &Env, upper: &str, branch: &str) {
    edit_journal(env, upper, |v| {
        if v["event"] == "created" {
            v["base"] = json!(branch);
        }
    });
}

fn inbox_has(env: &Env, kind: &str) -> bool {
    let inbox = env.hall(&env.repo, &["inbox"]);
    inbox.json["entries"]
        .to_string()
        .contains(&format!("\"{kind}\""))
}

#[test]
fn a_merge_that_never_lands_is_held_and_retry_merges_again() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (id, _, _) = shipped(&env, &gh, 1, "a.rs");
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "pr_merged").len(), 1);

    // The command exited 0, yet the PR is still open half an hour on.
    let old = (jiff::Timestamp::now() - jiff::SignedDuration::from_mins(30))
        .display_with_offset(jiff::tz::Offset::UTC)
        .to_string();
    edit_journal(&env, &id, |v| {
        if v["event"] == "pr_merged" {
            v["t"] = json!(old);
        }
    });
    std::fs::write(gh.parent().unwrap().join("state-1.txt"), "OPEN").unwrap();
    let step = pass(&env, &gh);
    assert!(
        step["what"]
            .as_str()
            .unwrap_or_default()
            .contains("merge_failed"),
        "{step}"
    );
    let held = events(&env, &id, "held");
    assert_eq!(held[0]["kind"], "merge_failed");
    assert!(inbox_has(&env, "merge_failed"));

    // Retry clears the merge, so the base is free and the PR merges again.
    assert_eq!(
        env.hall(&env.repo, &["retry", &id, "--reason", "try again"])
            .code,
        0
    );
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "pr_merged").len(), 2);

    // Delivered: the inbox entry is gone.
    delivered(&env, &id, 1);
    assert!(!inbox_has(&env, "merge_failed"));
}

#[test]
fn an_older_pr_github_is_still_checking_goes_first() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (older, _, sha) = shipped(&env, &gh, 1, "a.rs");
    let (newer, _, _) = shipped(&env, &gh, 2, "b.rs");
    pr(&gh, 1, "UNKNOWN", &sha, "", json!([]));

    pass(&env, &gh);
    assert!(events(&env, &older, "pr_merged").is_empty());
    assert!(events(&env, &newer, "pr_merged").is_empty());
    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &older)["status"], "unknown", "{q}");
    assert_eq!(status_of(&q, &newer)["status"], "queued", "{q}");

    pr(&gh, 1, "MERGEABLE", &sha, "", json!([]));
    pass(&env, &gh);
    assert_eq!(events(&env, &older, "pr_merged").len(), 1);
    assert!(events(&env, &newer, "pr_merged").is_empty());
}

#[test]
fn a_dirty_worktree_is_not_reopened_for_a_rebase() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (id, wt, _) = shipped(&env, &gh, 1, "a.rs");
    commit_file(&env.repo, "a.rs", "// main's a.rs\n");
    git(&env.repo, &["push", "-q", "origin", "main"]);
    std::fs::write(wt.join("a.rs"), "// someone is editing\n").unwrap();

    pass(&env, &gh);
    assert!(events(&env, &id, "rebase_requested").is_empty());
    assert_eq!(state(&env, &id), "closed");
    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &id)["status"], "not_ours", "{q}");
}

#[test]
fn a_stacked_pr_whose_parent_merged_says_a_person_retargets_it() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (lower, lower_wt, _) = shipped(&env, &gh, 1, "a.rs");
    let branch = git(&lower_wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let (upper, _, _) = shipped(&env, &gh, 2, "b.rs");
    set_pr_base(&gh, 2, &branch);
    stack_on(&env, &upper, &branch);
    delivered(&env, &lower, 1);

    let q = queue(&env, &gh);
    let e = status_of(&q, &upper);
    assert_eq!(e["status"], "waits_for", "{q}");
    let why = e["why"].as_str().unwrap();
    assert!(why.contains("retarget"), "{why}");
    pass(&env, &gh);
    assert!(events(&env, &upper, "pr_merged").is_empty());
}

#[test]
fn hall_status_says_what_the_merger_is_doing() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.lit", "[\"*.yml\"]");
    let (lit, _, _) = shipped(&env, &gh, 1, "ci.yml");
    let (waiter, _, sha) = shipped(&env, &gh, 2, "a.rs");
    pr(&gh, 2, "MERGEABLE", &sha, "Depends on #9", json!([]));
    let (merged, _, _) = shipped(&env, &gh, 3, "b.rs");
    pass(&env, &gh);

    let waiting = env.hall(&env.repo, &["status", &waiter]).stdout;
    assert!(waiting.contains("merger: waits_for"), "{waiting}");
    let merging = env.hall(&env.repo, &["status", &merged]).stdout;
    assert!(merging.contains("Merging: the merger merged"), "{merging}");
    let held = env.hall(&env.repo, &["status", &lit]).stdout;
    assert!(held.contains("(lit): ready to merge"), "{held}");
    assert!(inbox_has(&env, "lit"));

    // The PR merged and was delivered: nothing is left for you to do.
    delivered(&env, &lit, 1);
    assert!(!inbox_has(&env, "lit"));
}

/// Shas differ between runs.
fn scrub(v: &Value, shas: &[&str]) -> Value {
    let mut s = v.to_string();
    for sha in shas {
        s = s.replace(&sha[..7], "<sha>");
    }
    serde_json::from_str(&s).unwrap()
}

#[test]
fn hall_queue_json_is_pinned() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    let empty = env.hall(&env.repo, &["queue"]);
    insta::assert_json_snapshot!("queue_empty", empty.json);

    setup(&env);
    tip_checks(&gh, json!([{"name": "test", "conclusion": "success"}]));
    set_config(&env, "merge.lit", "[\"*.yml\"]");
    let (_, first_wt, s1) = shipped(&env, &gh, 1, "a.rs");
    let (_, _, s2) = shipped(&env, &gh, 2, "b.rs");
    let (_, _, s3) = shipped(&env, &gh, 3, "c.rs");
    pr(&gh, 3, "MERGEABLE", &s3, "Depends on #1", json!([]));
    let (_, _, s4) = shipped(&env, &gh, 4, "ci.yml");
    let (stacked, _, s5) = shipped(&env, &gh, 5, "d.rs");
    let branch = git(&first_wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
    set_pr_base(&gh, 5, &branch);
    stack_on(&env, &stacked, &branch);
    // An item of main reopened and in review, and a PR on its file.
    let (back, back_wt, s6) = shipped(&env, &gh, 6, "e.rs");
    let (_, _, s7) = shipped(&env, &gh, 7, "e.rs");
    reopen_in_review(&env, &back, &back_wt, 6, &s6);

    let q = queue(&env, &gh);
    insta::assert_json_snapshot!(
        "queue_two_bases",
        scrub(&q, &[&s1, &s2, &s3, &s4, &s5, &s6, &s7])
    );
}

#[test]
fn hall_queue_text_is_pinned() {
    use hallmark::commands::queue::QueueOut;
    use hallmark::merger::{Entry, Status};
    use hallmark::output::Render;
    let e = |position, id: &str, n, base: &str, status, why: &str| Entry {
        position,
        item: id.parse().unwrap(),
        title: format!("Change {id}"),
        pr_url: url(n),
        base: base.into(),
        status,
        why: why.into(),
        waits_for: vec![],
    };
    let out = QueueOut {
        mode: "auto".into(),
        require_ci: false,
        queue: vec![
            e(1, "H-0001", 1, "main", Status::Merging, "merged at abc1234"),
            e(2, "H-0002", 2, "main", Status::Ready, "ready: hallmarked"),
            e(
                3,
                "H-0003",
                3,
                "main",
                Status::Lit,
                "waiting for you: ci.yml",
            ),
            e(
                1,
                "H-0004",
                4,
                "hm/H-0002-x",
                Status::WaitsFor,
                "waits for #2",
            ),
            e(
                2,
                "H-0005",
                5,
                "hm/H-0002-x",
                Status::Updating,
                "being brought up to date (review); it ships again, then merges",
            ),
            Entry {
                waits_for: vec![url(5)],
                ..e(
                    3,
                    "H-0006",
                    6,
                    "hm/H-0002-x",
                    Status::WaitsFor,
                    "ready; first waits for #5 (d.rs)",
                )
            },
        ],
    };
    insta::assert_snapshot!("queue_text", out.render());
    let empty = QueueOut {
        mode: "off".into(),
        require_ci: true,
        queue: vec![],
    };
    insta::assert_snapshot!("queue_text_empty", empty.render());
}

/// Item `id` (PR `n`, shipped at `sha` from `wt`) reopened and sent to
/// review again: the loop is bringing it back.
fn reopen_in_review(env: &Env, id: &str, wt: &Path, n: u64, sha: &str) {
    append(
        env,
        id,
        "delivery",
        Body::Reopened {
            pr_url: url(n),
            pr_head: sha.into(),
            base: "main".into(),
            worktree: p(wt),
        },
    );
    commit_file(wt, "extra.rs", "// a fix\n");
    assert_eq!(env.hall(wt, &["ready"]).code, 0);
    assert_ne!(state(env, id), "development");
    assert_ne!(state(env, id), "closed");
}

fn hold(env: &Env, id: &str) {
    append(
        env,
        id,
        "test",
        Body::held(hallmark::item::HoldKind::Budget, "capped".into()),
    );
}

#[test]
fn an_older_pr_goes_first_while_a_newer_one_is_reopened_on_its_file() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (older, _, _) = shipped(&env, &gh, 1, "a.rs");
    let (newer, wt, sha) = shipped(&env, &gh, 5, "a.rs");
    reopen_in_review(&env, &newer, &wt, 5, &sha);

    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &older)["status"], "ready", "{q}");
    assert_eq!(status_of(&q, &newer)["status"], "updating", "{q}");
    pass(&env, &gh);
    assert_eq!(events(&env, &older, "pr_merged").len(), 1);
}

#[test]
fn a_reopened_item_in_review_claims_its_files_but_a_held_one_does_not() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (back, wt, sha) = shipped(&env, &gh, 1, "a.rs");
    let (overlap, _, _) = shipped(&env, &gh, 2, "a.rs");
    let (apart, _, _) = shipped(&env, &gh, 3, "b.rs");
    reopen_in_review(&env, &back, &wt, 1, &sha);

    let q = queue(&env, &gh);
    let e = status_of(&q, &overlap);
    assert_eq!(e["status"], "waits_for", "{q}");
    assert_eq!(e["waits_for"], json!([url(1)]), "{q}");
    assert_eq!(status_of(&q, &apart)["status"], "ready", "{q}");
    pass(&env, &gh);
    assert!(events(&env, &overlap, "pr_merged").is_empty());
    assert_eq!(events(&env, &apart, "pr_merged").len(), 1);

    hold(&env, &back);
    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &back)["status"], "held", "{q}");
    assert_eq!(status_of(&q, &overlap)["status"], "queued", "{q}");
}

#[test]
fn a_behind_pr_waits_for_an_earlier_pending_one_on_its_file() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (pending, _, sha) = shipped(&env, &gh, 1, "a.rs");
    let (behind, _, _) = shipped(&env, &gh, 2, "a.rs");
    let (apart, _, _) = shipped(&env, &gh, 3, "b.rs");
    commit_file(&env.repo, "a.rs", "// main's a.rs\n");
    git(&env.repo, &["push", "-q", "origin", "main"]);
    // Shipped again after the green run: its CI is pending.
    append(
        &env,
        &pending,
        "shipper",
        Body::Shipped {
            sha,
            pr_url: Some(url(1)),
        },
    );

    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &pending)["status"], "ci_pending", "{q}");
    let e = status_of(&q, &behind);
    assert_eq!(e["status"], "waits_for", "{q}");
    assert_eq!(e["waits_for"], json!([url(1)]), "{q}");
    pass(&env, &gh);
    assert!(events(&env, &behind, "rebase_requested").is_empty());
    assert_eq!(events(&env, &apart, "pr_merged").len(), 1);
}

#[test]
fn prs_that_cant_move_on_their_own_claim_nothing() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    // A held PR, a CI-red one, one that isn't ours, and one waiting for a PR
    // outside the queue: each has a later PR on the same file.
    let (held, _, _) = shipped(&env, &gh, 1, "a.rs");
    let (after_held, _, _) = shipped(&env, &gh, 2, "a.rs");
    let (red, _, _) = shipped(&env, &gh, 3, "b.rs");
    let (after_red, _, _) = shipped(&env, &gh, 4, "b.rs");
    let (foreign, _, _) = shipped(&env, &gh, 5, "c.rs");
    let (after_foreign, _, _) = shipped(&env, &gh, 6, "c.rs");
    let (outside, _, sha7) = shipped(&env, &gh, 7, "d.rs");
    let (after_outside, _, _) = shipped(&env, &gh, 8, "d.rs");
    hold(&env, &held);
    append(
        &env,
        &red,
        "ci",
        Body::PrChecks {
            pr_url: url(3),
            passed: false,
            failing: vec![],
            ended: None,
            not_started: None,
        },
    );
    pr(&gh, 5, "MERGEABLE", "deadbeef", "", json!([]));
    pr(&gh, 7, "MERGEABLE", &sha7, "Depends on #99", json!([]));
    std::fs::write(gh.parent().unwrap().join("state-99.txt"), "OPEN").unwrap();

    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &held)["status"], "held", "{q}");
    assert_eq!(status_of(&q, &red)["status"], "ci_red", "{q}");
    assert_eq!(status_of(&q, &foreign)["status"], "not_ours", "{q}");
    assert_eq!(status_of(&q, &outside)["status"], "waits_for", "{q}");
    // The first of them is ready; the rest are queued behind it, not
    // waiting on a file.
    assert_eq!(status_of(&q, &after_held)["status"], "ready", "{q}");
    assert_eq!(status_of(&q, &after_red)["status"], "queued", "{q}");
    assert_eq!(status_of(&q, &after_foreign)["status"], "queued", "{q}");
    assert_eq!(status_of(&q, &after_outside)["status"], "queued", "{q}");
}

#[test]
fn a_conflicting_pr_on_a_lit_path_is_brought_up_to_date_before_you_are_asked() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.lit", "[\"*.yml\"]");
    let (id, _, sha) = shipped(&env, &gh, 1, "ci.yml");
    pr(&gh, 1, "CONFLICTING", &sha, "", json!([]));
    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &id)["status"], "conflicting", "{q}");
    pass(&env, &gh);
    assert_eq!(state(&env, &id), "development");
    assert!(events(&env, &id, "held").is_empty());
}

/// Shipped again after its green run: its CI hasn't reported at the new
/// head.
fn ci_pending(env: &Env, id: &str, n: u64, sha: &str) {
    append(
        env,
        id,
        "shipper",
        Body::Shipped {
            sha: sha.into(),
            pr_url: Some(url(n)),
        },
    );
}

#[test]
fn a_conflicting_pr_whose_ci_never_reports_is_still_brought_up_to_date() {
    // GitHub runs no pull_request workflows on a conflicting PR, so waiting
    // for its CI would wait for good, and block every PR on its files.
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (id, _, sha) = shipped(&env, &gh, 1, "a.rs");
    let (after, _, _) = shipped(&env, &gh, 2, "a.rs");
    ci_pending(&env, &id, 1, &sha);
    pr(&gh, 1, "CONFLICTING", &sha, "", json!([]));

    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &id)["status"], "conflicting", "{q}");
    assert_eq!(status_of(&q, &after)["status"], "waits_for", "{q}");
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "rebase_requested").len(), 1);
    assert_eq!(state(&env, &id), "development");
    assert!(events(&env, &after, "pr_merged").is_empty());
}

#[test]
fn while_a_merge_waits_for_delivery_other_lanes_are_still_brought_up_to_date() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (merged, _, _) = shipped(&env, &gh, 1, "a.rs");
    let (other_lane, _, _) = shipped(&env, &gh, 2, "b.rs");
    let (same_lane, _, _) = shipped(&env, &gh, 3, "a.rs");
    pass(&env, &gh);
    assert_eq!(events(&env, &merged, "pr_merged").len(), 1);
    // Main moves on both files before the watch records #1 delivered.
    commit_file(&env.repo, "a.rs", "// main's a.rs\n");
    commit_file(&env.repo, "b.rs", "// main's b.rs\n");
    git(&env.repo, &["push", "-q", "origin", "main"]);

    pass(&env, &gh);
    assert_eq!(events(&env, &other_lane, "rebase_requested").len(), 1);
    assert_eq!(state(&env, &same_lane), "closed");
    assert!(events(&env, &same_lane, "rebase_requested").is_empty());
    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &merged)["status"], "merging", "{q}");
    let e = status_of(&q, &same_lane);
    assert_eq!(e["status"], "waits_for", "{q}");
    assert_eq!(e["waits_for"], json!([url(1)]), "{q}");
}

#[test]
fn a_pr_waiting_for_a_reopened_one_still_claims_its_files() {
    // #3 doesn't jump #2: whichever merged second would be rebased twice.
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (back, wt, sha) = shipped(&env, &gh, 1, "a.rs");
    let (both, _, _) = shipped_files(&env, &gh, 2, &["a.rs", "b.rs"]);
    let (later, _, _) = shipped(&env, &gh, 3, "b.rs");
    reopen_in_review(&env, &back, &wt, 1, &sha);
    commit_file(&env.repo, "b.rs", "// main's b.rs\n");
    git(&env.repo, &["push", "-q", "origin", "main"]);

    let q = queue(&env, &gh);
    let e = status_of(&q, &both);
    assert_eq!(e["status"], "waits_for", "{q}");
    assert_eq!(e["waits_for"], json!([url(1)]), "{q}");
    let e = status_of(&q, &later);
    assert_eq!(e["status"], "waits_for", "{q}");
    assert_eq!(e["waits_for"], json!([url(2)]), "{q}");
    pass(&env, &gh);
    assert!(events(&env, &both, "rebase_requested").is_empty());
    assert!(events(&env, &later, "rebase_requested").is_empty());
}

#[test]
fn a_lit_pr_on_a_claimed_file_waits_before_you_are_asked() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.lit", "[\"*.yml\"]");
    let (pending, _, sha) = shipped(&env, &gh, 1, "a.rs");
    let (lit, _, _) = shipped_files(&env, &gh, 2, &["a.rs", "ci.yml"]);
    ci_pending(&env, &pending, 1, &sha);

    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &pending)["status"], "ci_pending", "{q}");
    let e = status_of(&q, &lit);
    assert_eq!(e["status"], "waits_for", "{q}");
    assert_eq!(e["waits_for"], json!([url(1)]), "{q}");
    pass(&env, &gh);
    assert!(events(&env, &lit, "held").is_empty());
}

#[test]
fn a_pr_that_depends_on_a_held_one_claims_nothing() {
    // A person's hold on #1 stalls #2, which depends on it, but not #3,
    // which only shares a file with #2.
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (held, _, _) = shipped(&env, &gh, 1, "a.rs");
    let (dependent, _, sha2) = shipped(&env, &gh, 2, "b.rs");
    let (after, _, _) = shipped(&env, &gh, 3, "b.rs");
    pr(&gh, 2, "MERGEABLE", &sha2, "Depends on #1", json!([]));
    hold(&env, &held);

    let q = queue(&env, &gh);
    let e = status_of(&q, &dependent);
    assert_eq!(e["status"], "waits_for", "{q}");
    assert_eq!(e["waits_for"], json!([url(1)]), "{q}");
    assert_eq!(status_of(&q, &after)["status"], "ready", "{q}");
    pass(&env, &gh);
    assert_eq!(events(&env, &after, "pr_merged").len(), 1);
    assert!(events(&env, &dependent, "pr_merged").is_empty());
}

#[test]
fn a_pr_whose_ci_never_reports_stops_claiming_its_files_when_the_watch_gives_up() {
    // CI with a `paths-ignore` that skips every file #1 changes never
    // reports: once the CI watch gives up, #1 holds up only itself.
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (silent, _, sha) = shipped(&env, &gh, 1, "docs.md");
    let (after, _, _) = shipped_files(&env, &gh, 2, &["docs.md", "b.rs"]);
    ci_pending(&env, &silent, 1, &sha);
    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &after)["status"], "waits_for", "{q}");

    // Shipped a day ago, after a green run on an earlier head.
    let ago = |h| {
        (jiff::Timestamp::now() - jiff::SignedDuration::from_hours(h))
            .display_with_offset(jiff::tz::Offset::UTC)
            .to_string()
    };
    let (shipped_at, green_at) = (ago(25), ago(26));
    edit_journal(&env, &silent, |v| {
        if v["event"] == "shipped" {
            v["t"] = json!(shipped_at);
        } else if v["event"] == "pr_checks" {
            v["t"] = json!(green_at);
        }
    });
    let q = queue(&env, &gh);
    let e = status_of(&q, &silent);
    assert_eq!(e["status"], "ci_pending", "{q}");
    assert!(e["why"].as_str().unwrap().contains("gave up"), "{q}");
    assert_eq!(status_of(&q, &after)["status"], "ready", "{q}");
    pass(&env, &gh);
    assert_eq!(events(&env, &after, "pr_merged").len(), 1);
}

#[test]
fn each_pass_keeps_its_plan_for_the_terminal_app() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (first, _, _) = shipped(&env, &gh, 1, "a.rs");
    let (second, _, _) = shipped(&env, &gh, 2, "b.rs");
    let (at, plan) = hallmark::merger::last_plan(&hall(&env));
    assert!(at.is_none() && plan.is_empty(), "no pass yet");

    pass(&env, &gh);
    let (at, plan) = hallmark::merger::last_plan(&hall(&env));
    assert!(at.is_some());
    let got: Vec<(String, &str, u32)> = plan
        .iter()
        .map(|e| (e.item.to_string(), e.status.as_str(), e.position))
        .collect();
    assert_eq!(
        got,
        vec![(first.clone(), "ready", 1), (second.clone(), "queued", 2)]
    );

    // The last PR left: the plan is empty, not the last one.
    delivered(&env, &first, 1);
    pass(&env, &gh);
    delivered(&env, &second, 2);
    pass(&env, &gh);
    let (_, plan) = hallmark::merger::last_plan(&hall(&env));
    assert!(plan.is_empty(), "{plan:?}");
}

/// What the fake GitHub says about the check runs on the base's tip.
fn tip_checks(gh: &Path, runs: Value) {
    std::fs::write(
        gh.parent().unwrap().join("tip-checks.json"),
        json!({ "check_runs": runs }).to_string(),
    )
    .unwrap();
}

#[test]
fn with_update_conflicts_a_clean_green_pr_merges_without_a_rebase() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.update", "\"conflicts\"");
    let (clean, _, _) = shipped(&env, &gh, 1, "a.rs");
    let (conflicting, _, sha2) = shipped(&env, &gh, 2, "b.rs");
    pr(&gh, 2, "CONFLICTING", &sha2, "", json!([]));
    commit_file(&env.repo, "a.rs", "// main's a.rs\n");
    commit_file(&env.repo, "b.rs", "// main's b.rs\n");
    git(&env.repo, &["push", "-q", "origin", "main"]);

    let q = queue(&env, &gh);
    let e = status_of(&q, &clean);
    assert_eq!(e["status"], "ready", "{q}");
    assert!(
        e["why"]
            .as_str()
            .unwrap()
            .contains("merges cleanly as it is"),
        "{q}"
    );
    // A real conflict is still brought up to date.
    assert_eq!(status_of(&q, &conflicting)["status"], "conflicting", "{q}");
    pass(&env, &gh);
    assert_eq!(events(&env, &clean, "pr_merged").len(), 1);
    assert!(events(&env, &clean, "rebase_requested").is_empty());
    assert_eq!(events(&env, &conflicting, "rebase_requested").len(), 1);
}

#[test]
fn a_red_base_stops_the_line_until_it_is_green_again() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (ready, _, _) = shipped(&env, &gh, 1, "a.rs");
    let (behind, _, _) = shipped(&env, &gh, 2, "b.rs");
    commit_file(&env.repo, "b.rs", "// main's b.rs\n");
    git(&env.repo, &["push", "-q", "origin", "main"]);
    tip_checks(
        &gh,
        json!([
            {"name": "test (ubuntu-latest)", "conclusion": "failure"},
            {"name": "fmt", "conclusion": "success"},
            {"name": "Scorecard", "conclusion": "cancelled"},
            {"name": "clippy", "conclusion": null}
        ]),
    );

    let q = queue(&env, &gh);
    let e = status_of(&q, &ready);
    assert_eq!(e["status"], "queued", "{q}");
    assert!(
        e["why"]
            .as_str()
            .unwrap()
            .contains("main is red (test (ubuntu-latest) failed)"),
        "{q}"
    );
    pass(&env, &gh);
    assert!(events(&env, &ready, "pr_merged").is_empty());
    assert!(events(&env, &behind, "rebase_requested").is_empty());
    assert!(inbox_has(&env, "base_red"));

    // The entry names the tip and the checks that failed.
    let inbox = env.hall(&env.repo, &["inbox"]).json["entries"].to_string();
    assert!(inbox.contains("test (ubuntu-latest)"), "{inbox}");
    assert!(
        inbox.contains(&git(&env.repo, &["rev-parse", "origin/main"])[..7]),
        "{inbox}"
    );

    // Green again, with only a cancelled run besides: it goes on.
    tip_checks(
        &gh,
        json!([
            {"name": "test (ubuntu-latest)", "conclusion": "success"},
            {"name": "Scorecard", "conclusion": "cancelled"}
        ]),
    );
    pass(&env, &gh);
    assert_eq!(events(&env, &ready, "pr_merged").len(), 1);
    assert_eq!(events(&env, &behind, "rebase_requested").len(), 1);
    assert!(!inbox_has(&env, "base_red"));
}

#[test]
fn a_merge_waits_while_the_base_tip_is_still_running_checks() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (ready, _, _) = shipped(&env, &gh, 1, "a.rs");
    let (behind, _, _) = shipped(&env, &gh, 2, "b.rs");
    commit_file(&env.repo, "b.rs", "// main's b.rs\n");
    git(&env.repo, &["push", "-q", "origin", "main"]);
    tip_checks(
        &gh,
        json!([
            {"name": "test", "conclusion": null},
            {"name": "fmt", "conclusion": "success"}
        ]),
    );
    let q = queue(&env, &gh);
    let e = status_of(&q, &ready);
    assert_eq!(e["status"], "queued", "{q}");
    assert!(
        e["why"].as_str().unwrap().contains("CI is still running"),
        "{q}"
    );
    pass(&env, &gh);
    assert!(events(&env, &ready, "pr_merged").is_empty());
    // Rebases go on; nothing red is recorded.
    assert_eq!(events(&env, &behind, "rebase_requested").len(), 1);
    assert!(!inbox_has(&env, "base_red"));

    tip_checks(&gh, json!([{"name": "test", "conclusion": "success"}]));
    pass(&env, &gh);
    assert_eq!(events(&env, &ready, "pr_merged").len(), 1);
}

#[test]
fn base_red_leaves_when_the_base_goes_green_with_every_pr_waiting_on_ci() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (pending, _, _) = shipped_ci(&env, &gh, 1, &["a.rs"], false);
    let (ready, _, _) = shipped(&env, &gh, 2, "b.rs");
    tip_checks(&gh, json!([{"name": "test", "conclusion": "failure"}]));
    pass(&env, &gh);
    assert!(inbox_has(&env, "base_red"));
    assert!(events(&env, &ready, "pr_merged").is_empty());
    // The only ready PR leaves the line (the merger reads the journal): nothing
    // is ready, and the base turns green.
    delivered(&env, &ready, 2);
    tip_checks(&gh, json!([{"name": "test", "conclusion": "success"}]));
    pass(&env, &gh);
    assert!(!inbox_has(&env, "base_red"));
    assert!(events(&env, &pending, "pr_merged").is_empty());
    assert!(events(&env, &ready, "pr_merged").is_empty());
}

#[test]
fn a_timed_out_check_on_the_tip_stops_the_line() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (ready, _, _) = shipped(&env, &gh, 1, "a.rs");
    tip_checks(&gh, json!([{"name": "audit", "conclusion": "timed_out"}]));
    pass(&env, &gh);
    assert!(events(&env, &ready, "pr_merged").is_empty());
    assert!(inbox_has(&env, "base_red"));
}

#[test]
fn a_lit_pr_on_a_red_base_is_not_put_to_a_person() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.lit", "[\"*.yml\"]");
    let (lit, _, _) = shipped(&env, &gh, 1, "ci.yml");
    tip_checks(&gh, json!([{"name": "test", "conclusion": "failure"}]));
    let q = queue(&env, &gh);
    assert_eq!(status_of(&q, &lit)["status"], "queued", "{q}");
    pass(&env, &gh);
    assert!(events(&env, &lit, "held").is_empty());
    assert!(!inbox_has(&env, "lit"));
}

#[test]
fn turning_the_merger_off_clears_base_red() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    shipped(&env, &gh, 1, "a.rs");
    tip_checks(&gh, json!([{"name": "test", "conclusion": "failure"}]));
    pass(&env, &gh);
    assert!(inbox_has(&env, "base_red"));
    set_config(&env, "merge.mode", "\"off\"");
    pass(&env, &gh);
    assert!(!inbox_has(&env, "base_red"));
}

#[test]
fn an_unreadable_tip_keeps_a_red_base_stopped() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (ready, _, _) = shipped(&env, &gh, 1, "a.rs");
    tip_checks(&gh, json!([{"name": "test", "conclusion": "failure"}]));
    pass(&env, &gh);
    assert!(inbox_has(&env, "base_red"));

    // The check-runs call now fails: main is still the same red tip.
    std::fs::remove_file(gh.parent().unwrap().join("tip-checks.json")).unwrap();
    // `hall queue` agrees with the worker: still stopped, guard not "off".
    let q = queue(&env, &gh);
    let e = status_of(&q, &ready);
    assert_eq!(e["status"], "queued", "{q}");
    assert!(!e["why"].as_str().unwrap().contains("guard is off"), "{q}");
    pass(&env, &gh);
    assert!(events(&env, &ready, "pr_merged").is_empty());
    assert!(inbox_has(&env, "base_red"));
}

#[test]
fn an_unreadable_tip_says_the_guard_is_off() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (ready, _, _) = shipped(&env, &gh, 1, "a.rs");
    let q = queue(&env, &gh);
    assert!(
        status_of(&q, &ready)["why"]
            .as_str()
            .unwrap()
            .contains("red-base guard is off"),
        "{q}"
    );
    pass(&env, &gh);
    assert_eq!(events(&env, &ready, "pr_merged").len(), 1);
}

/// Make the merger think it first saw its tip pending `secs` ago.
fn age_pending(env: &Env, secs: i64) {
    let state = env.repo.join(".git/hallmark/merger.json");
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&state).unwrap()).unwrap();
    let old = (jiff::Timestamp::now() - jiff::SignedDuration::from_secs(secs))
        .display_with_offset(jiff::tz::Offset::UTC)
        .to_string();
    for (_, p) in v["pending"].as_object_mut().unwrap() {
        p[1] = json!(old);
    }
    std::fs::write(&state, v.to_string()).unwrap();
}

#[test]
fn a_tip_with_no_check_runs_yet_is_waited_for_then_counts_as_green() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (first, _, _) = shipped(&env, &gh, 1, "a.rs");
    tip_checks(&gh, json!([]));
    // The queue says no CI has started, not that CI is running.
    let q = queue(&env, &gh);
    let why = status_of(&q, &first)["why"].as_str().unwrap().to_string();
    assert!(why.contains("no CI on main yet"), "{why}");
    assert!(!why.contains("still running"), "{why}");
    pass(&env, &gh);
    assert!(events(&env, &first, "pr_merged").is_empty());
    // Still nothing long after: the repo has no CI on the base.
    age_pending(&env, 3600);
    let q = queue(&env, &gh);
    let e = status_of(&q, &first);
    assert_eq!(e["status"], "ready", "{q}");
    assert!(
        e["why"].as_str().unwrap().ends_with("; no CI on main"),
        "{q}"
    );
    pass(&env, &gh);
    assert_eq!(events(&env, &first, "pr_merged").len(), 1);
}

#[test]
fn without_require_ci_a_tip_with_no_check_runs_is_green_at_once() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.require_ci", "false");
    let (first, _, _) = shipped(&env, &gh, 1, "a.rs");
    tip_checks(&gh, json!([]));
    let q = queue(&env, &gh);
    let e = status_of(&q, &first);
    assert_eq!(e["status"], "ready", "{q}");
    let why = e["why"].as_str().unwrap();
    assert!(why.ends_with("; no CI on main"), "{why}");
    assert!(!why.contains("still running"), "{why}");
    // No five-minute pause: the first pass merges, and nothing is pending.
    pass(&env, &gh);
    assert_eq!(events(&env, &first, "pr_merged").len(), 1);
    let state: Value = serde_json::from_str(
        &std::fs::read_to_string(env.repo.join(".git/hallmark/merger.json")).unwrap(),
    )
    .unwrap();
    assert!(
        state["pending"].as_object().is_none_or(|p| p.is_empty()),
        "{state}"
    );
}

#[test]
fn without_require_ci_a_red_or_running_tip_still_holds_the_line() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.require_ci", "false");
    let (first, _, _) = shipped(&env, &gh, 1, "a.rs");
    tip_checks(&gh, json!([{"name": "test", "conclusion": null}]));
    let q = queue(&env, &gh);
    let e = status_of(&q, &first);
    assert_eq!(e["status"], "queued", "{q}");
    assert!(
        e["why"].as_str().unwrap().contains("CI is still running"),
        "{q}"
    );
    pass(&env, &gh);
    assert!(events(&env, &first, "pr_merged").is_empty());

    tip_checks(&gh, json!([{"name": "test", "conclusion": "failure"}]));
    pass(&env, &gh);
    assert!(events(&env, &first, "pr_merged").is_empty());
    assert!(inbox_has(&env, "base_red"));

    tip_checks(&gh, json!([{"name": "test", "conclusion": "success"}]));
    pass(&env, &gh);
    assert_eq!(events(&env, &first, "pr_merged").len(), 1);
}

#[test]
fn a_check_waiting_on_a_person_is_not_running_ci() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (first, _, _) = shipped(&env, &gh, 1, "a.rs");
    tip_checks(
        &gh,
        json!([
            {"name": "test", "status": "completed", "conclusion": "success"},
            {"name": "deploy", "status": "waiting", "conclusion": null}
        ]),
    );
    pass(&env, &gh);
    assert_eq!(events(&env, &first, "pr_merged").len(), 1);
}

#[test]
fn checks_running_for_too_long_stop_holding_the_line() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (first, _, _) = shipped(&env, &gh, 1, "a.rs");
    tip_checks(
        &gh,
        json!([{"name": "test", "status": "in_progress", "conclusion": null}]),
    );
    pass(&env, &gh);
    assert!(events(&env, &first, "pr_merged").is_empty());
    age_pending(&env, 7 * 3600);
    pass(&env, &gh);
    assert_eq!(events(&env, &first, "pr_merged").len(), 1);
}

#[test]
fn a_red_base_stays_in_the_inbox_while_the_fix_is_still_running() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (ready, _, _) = shipped(&env, &gh, 1, "a.rs");
    tip_checks(&gh, json!([{"name": "test", "conclusion": "failure"}]));
    pass(&env, &gh);
    assert!(inbox_has(&env, "base_red"));
    // A person merged the fix by hand: main moved, its checks are running.
    commit_file(&env.repo, "fix.rs", "// fix\n");
    git(&env.repo, &["push", "-q", "origin", "main"]);
    tip_checks(&gh, json!([{"name": "test", "conclusion": null}]));
    pass(&env, &gh);
    assert!(inbox_has(&env, "base_red"));
    assert!(events(&env, &ready, "pr_merged").is_empty());
    tip_checks(&gh, json!([{"name": "test", "conclusion": "success"}]));
    pass(&env, &gh);
    assert!(!inbox_has(&env, "base_red"));
}

#[test]
fn base_red_leaves_when_the_queue_empties() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    let (only, _, _) = shipped(&env, &gh, 1, "a.rs");
    tip_checks(&gh, json!([{"name": "test", "conclusion": "failure"}]));
    pass(&env, &gh);
    assert!(inbox_has(&env, "base_red"));
    delivered(&env, &only, 1);
    pass(&env, &gh);
    assert!(!inbox_has(&env, "base_red"));
}

#[test]
fn the_by_hand_hint_names_the_repos_own_merge_command() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    set_config(&env, "merge.command", "\"gh pr merge {pr} --merge\"");
    shipped(&env, &gh, 1, "a.rs");
    tip_checks(&gh, json!([{"name": "test", "conclusion": "failure"}]));
    let q = queue(&env, &gh);
    assert!(q.to_string().contains("gh pr merge {pr} --merge"), "{q}");
    pass(&env, &gh);
    let inbox = env.hall(&env.repo, &["inbox"]).json["entries"].to_string();
    assert!(inbox.contains("gh pr merge {pr} --merge"), "{inbox}");
    assert!(!inbox.contains("--admin"), "{inbox}");
}

#[test]
fn locked_contracts_require_human_approval_in_the_merger() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    setup(&env);
    // 1. Default `[contracts]`: locked = ["specs/**", "tests/e2e/**"],
    //    require_approval = "one_approval". A PR touching specs/ waits.
    let (id, _, head) = shipped(&env, &gh, 1, "specs/Billing.tla");
    pass(&env, &gh);
    assert!(events(&env, &id, "pr_merged").is_empty());
    let q = queue(&env, &gh);
    let why = q["queue"][0]["why"].as_str().unwrap_or("");
    assert!(why.contains("1 approval"), "{q}");
    assert!(why.contains("locked contract: specs/Billing.tla"), "{q}");

    // Once a person approves at the current head, it merges.
    pr(
        &gh,
        1,
        "MERGEABLE",
        &head,
        "",
        json!([{
            "author": {"login": "alice"},
            "authorAssociation": "MEMBER",
            "state": "APPROVED",
            "commit": {"oid": head}
        }]),
    );
    pass(&env, &gh);
    assert_eq!(events(&env, &id, "pr_merged").len(), 1);
    delivered(&env, &id, 1);

    // 2. With require_approval = "lit", a locked E2E test waits for you and
    //    `hall retry` lets it merge.
    assert_eq!(
        env.hall(
            &env.repo,
            &["config", "set", "contracts.require_approval", "lit"]
        )
        .code,
        0
    );
    let (id2, _, _) = shipped(&env, &gh, 2, "tests/e2e/checkout.spec.ts");
    pass(&env, &gh);
    assert!(events(&env, &id2, "pr_merged").is_empty());
    let q2 = queue(&env, &gh);
    assert_eq!(q2["queue"][0]["status"], "lit", "{q2}");
    assert_eq!(
        env.hall(&env.repo, &["retry", &id2, "--reason", "e2e reviewed"])
            .code,
        0
    );
    pass(&env, &gh);
    assert_eq!(events(&env, &id2, "pr_merged").len(), 1);
    delivered(&env, &id2, 2);

    // 3. With require_approval = "off", a new PR on a locked path merges on its hallmark.
    assert_eq!(
        env.hall(
            &env.repo,
            &["config", "set", "contracts.require_approval", "off"]
        )
        .code,
        0
    );
    let (id3, _, _) = shipped(&env, &gh, 3, "tests/e2e/login.spec.ts");
    pass(&env, &gh);
    assert_eq!(events(&env, &id3, "pr_merged").len(), 1);
}

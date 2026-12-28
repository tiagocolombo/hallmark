//! Workstream C: the shipper (the Dispatch Dock), `hall export` and
//! `hall history`. Ships go to a local bare remote, never to GitHub.

use crate::c_support::*;
use crate::common::{Env, commit_file, git, p};
use hallmark::findings::{Lens, PriorStatus, Severity};
use insta::assert_json_snapshot;
use serde_json::{Value, json};

fn scrub(env: &Env, v: &Value) -> Value {
    let s = v.to_string().replace(&p(&env.root), "[root]");
    serde_json::from_str(&s).unwrap()
}

fn ship_pass(env: &Env) -> Value {
    let script = env.script(json!([]));
    let r = env.hall_fake(
        &env.repo,
        &script,
        &["daemon", "run", "--once", "--only", "shipper"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    r.json["steps"][0].clone()
}

fn item_file(env: &Env, id: &str, name: &str) -> std::path::PathBuf {
    env.repo.join(".git/hallmark/items").join(id).join(name)
}

#[test]
fn ships_to_a_local_remote() {
    let env = Env::initialized();
    let remote = bare_remote(&env);
    set_config(&env, "ship", &toml("git push -q -u origin {branch}"));
    let (id, wt, sha) = hallmarked_item(&env, "Retry webhooks");
    assert_eq!(state(&env, &id), "hallmarked");

    let step = ship_pass(&env);
    assert_eq!(step["progress"], "worked", "{step}");
    assert!(step["what"].as_str().unwrap().contains("shipped"), "{step}");
    assert_eq!(state(&env, &id), "closed");
    let shipped = events(&env, &id, "shipped");
    // Invariant `NoDoubleShip`: each item ships at most once.
    assert_eq!(shipped.len(), 1);
    assert_eq!(shipped[0]["actor"], "shipper");
    assert_eq!(shipped[0]["sha"], sha.as_str());
    assert!(shipped[0]["pr_url"].is_null());
    // Invariant `OnlyHallmarkedCommitShips`: the remote receives the exact hallmarked SHA.
    let branch = git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let remote_sha = git(&remote, &["rev-parse", &format!("refs/heads/{branch}")]);
    assert_eq!(remote_sha, sha);

    // The description: What, Why, How, Testing and How to revert, and
    // nothing of the review.
    let body = std::fs::read_to_string(item_file(&env, &id, "pr-body.md")).unwrap();
    assert_eq!(
        body,
        format!(
            "## What\n\nRetry webhooks\n\n## Why\n\nRetry webhooks\n\n## How\n\n\
             - change retry.rs\n\n## Testing\n\nThis repository has no gates \
             configured.\n\n## How to revert\n\n`git revert` the commit this PR \
             lands as on `main`; the author listed no other steps.\n\n## Risk\n\nA person \
             merges it: `[merge] mode` is off.\n\n---\n\nReviewed and \
             hallmarked as {id}: the review is in the comments.\n"
        )
    );
    // The review, for the PR comment: the summary, each finding and how it
    // stands, the checks, the record.
    let review = std::fs::read_to_string(item_file(&env, &id, "review.md")).unwrap();
    for s in [
        "<!-- hallmark:review -->\n## Hallmark review: approved",
        "Round 1: retries are safe with the row lock.",
        "Hallmarked at",
        "reviewed by claude-opus-5-5",
        "### Findings",
        "- **F1** minor · evidence · `retry.rs:3` · No retry test\n  - Still open (minor rides along).",
        &format!("The full record stays local: `hall export {id}`."),
    ] {
        assert!(review.contains(s), "{s} in\n{review}");
    }
    assert!(!review.contains("Why it was reviewed again"));
    // No PR URL came back, so there was nothing to comment on.
    assert!(!step["what"].as_str().unwrap().contains("review"), "{step}");
    // And the export, written after shipping.
    let export = std::fs::read_to_string(item_file(&env, &id, "export.md")).unwrap();
    assert!(export.contains("shipped"), "{export}");
    // Nothing left to ship.
    assert_eq!(ship_pass(&env)["progress"], "idle");
}

#[test]
fn ship_reports_the_pr_url_and_closes_the_issue() {
    let env = Env::initialized();
    bare_remote(&env);
    set_config(
        &env,
        "ship",
        &toml(
            "git push -q origin {branch} && echo Opened https://github.com/acme/app/pull/7 for {issue}",
        ),
    );
    set_config(&env, "review_comment", &toml(""));
    let (id, _, _) = hallmarked_item(&env, "Retry webhooks");
    // Give the item an issue, as `hall new --issue 212` would have.
    let events_path = item_file(&env, &id, "events.jsonl");
    let text = std::fs::read_to_string(&events_path).unwrap();
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let mut first: Value = serde_json::from_str(&lines[0]).unwrap();
    first["issue"] = json!({"number": 212});
    lines[0] = first.to_string();
    std::fs::write(&events_path, lines.join("\n") + "\n").unwrap();
    assert_eq!(env.hall(&env.repo, &["reindex"]).code, 0);

    let step = ship_pass(&env);
    assert_eq!(
        step["what"],
        format!("{id} shipped: https://github.com/acme/app/pull/7"),
        "{step}"
    );
    let status = env.hall(&env.repo, &["status", &id]);
    assert_eq!(status.json["pr_url"], "https://github.com/acme/app/pull/7");
    let body = std::fs::read_to_string(item_file(&env, &id, "pr-body.md")).unwrap();
    assert!(body.contains("Closes #212"), "{body}");
    // `review_comment = ""` posts nothing, so the description doesn't claim it.
    assert!(!body.contains("in the comments"), "{body}");
    assert!(body.contains("the review stays local"), "{body}");
}

/// A hallmarked item whose author said what, why and how with
/// `propose-ready`, on two commits.
fn proposed_item(env: &Env) -> (String, std::path::PathBuf) {
    let (id, wt) = env.new_item("Retry webhooks");
    commit_file(&wt, "retry.rs", "fn retry() {}\n");
    commit_file(&wt, "backoff.rs", "fn backoff() {}\n");
    let r = env.hall(
        &wt,
        &[
            "propose-ready",
            "--summary",
            "Failed webhook deliveries are retried with backoff.",
            "--why",
            "Receivers that blip lose events today; #88 lost a day of orders.",
            "--how",
            "A retry loop around `deliver`, with jittered backoff capped at 5 tries.",
            "--tested",
            "Ran the receiver against a flaky endpoint for an hour; every event arrived once.",
            "--revert",
            "Turn `webhooks.retry` off first; the retry table is additive and can stay.",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let sha = git(&wt, &["rev-parse", "HEAD"]);
    append(env, &id, "assayer", checks(&sha, 1, true, vec![]));
    append(
        env,
        &id,
        "assayer",
        verdict(&sha, 1, vec![], vec![], counts(0, 0, 0, 0)),
    );
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    hallmark::stamp::strike(
        &repo,
        id.parse().unwrap(),
        &sha,
        1,
        None,
        "assayer",
        counts(0, 0, 0, 0),
    )
    .unwrap();
    (id, wt)
}

#[test]
fn the_description_takes_what_why_and_how_from_the_author() {
    let env = Env::initialized();
    bare_remote(&env);
    set_config(&env, "ship", &toml("git push -q -u origin {branch}"));
    let (id, _) = proposed_item(&env);
    assert_eq!(ship_pass(&env)["progress"], "worked");
    let body = std::fs::read_to_string(item_file(&env, &id, "pr-body.md")).unwrap();
    assert!(
        body.starts_with(
            "## What\n\nFailed webhook deliveries are retried with backoff.\n\n\
             ## Why\n\nReceivers that blip lose events today; #88 lost a day of orders.\n\n\
             ## How\n\nA retry loop around `deliver`, with jittered backoff capped at 5 tries.\n\n\
             ## Testing\n\nRan the receiver against a flaky endpoint for an hour; every event \
             arrived once.\n\nThis repository has no gates configured.\n\n\
             ## How to revert\n\nTurn `webhooks.retry` off first; the retry table is additive \
             and can stay.\n\nAlso `git revert` the commit this PR lands as on `main`.\n"
        ),
        "{body}"
    );
    assert!(
        !body.contains("Hallmarked at") && !body.contains("### Checks"),
        "{body}"
    );
}

#[test]
fn without_the_authors_how_the_commits_are_listed_and_the_request_is_why() {
    let env = Env::initialized();
    bare_remote(&env);
    set_config(&env, "ship", &toml("git push -q -u origin {branch}"));
    let r = env.hall(
        &env.repo,
        &[
            "new",
            "--no-split",
            "--title",
            "Retry webhooks",
            "Receivers lose events when they blip",
        ],
    );
    let id = r.json["id"].as_str().unwrap().to_string();
    let wt = std::path::PathBuf::from(r.json["worktree"].as_str().unwrap());
    commit_file(&wt, "retry.rs", "fn retry() {}\n");
    commit_file(&wt, "backoff.rs", "fn backoff() {}\n");
    assert_eq!(env.hall(&wt, &["ready"]).code, 0);
    let sha = git(&wt, &["rev-parse", "HEAD"]);
    append(&env, &id, "assayer", checks(&sha, 1, true, vec![]));
    append(
        &env,
        &id,
        "assayer",
        verdict(&sha, 1, vec![], vec![], counts(0, 0, 0, 0)),
    );
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    hallmark::stamp::strike(
        &repo,
        id.parse().unwrap(),
        &sha,
        1,
        None,
        "assayer",
        counts(0, 0, 0, 0),
    )
    .unwrap();
    assert_eq!(ship_pass(&env)["progress"], "worked");
    let body = std::fs::read_to_string(item_file(&env, &id, "pr-body.md")).unwrap();
    assert!(
        body.starts_with(
            "## What\n\nRetry webhooks\n\n## Why\n\nReceivers lose events when they blip\n\n\
             ## How\n\n- change retry.rs\n- change backoff.rs\n"
        ),
        "{body}"
    );
}

#[test]
fn the_review_is_posted_as_a_comment_once_the_pr_is_known() {
    let env = Env::initialized();
    bare_remote(&env);
    set_config(
        &env,
        "ship",
        &toml("git push -q origin {branch} && echo Opened https://github.com/acme/app/pull/7"),
    );
    // Portable: the comment command echoes what it was given.
    set_config(
        &env,
        "review_comment",
        &toml("echo posted {pr} {review_file}"),
    );
    let (id, _, _) = hallmarked_item(&env, "Retry webhooks");
    let step = ship_pass(&env);
    assert_eq!(
        step["what"],
        format!("{id} shipped: https://github.com/acme/app/pull/7; the review is in a comment"),
        "{step}"
    );
    let runs = item_file(&env, &id, "runs");
    let log = std::fs::read_dir(&runs)
        .unwrap()
        .filter_map(|e| e.ok())
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .ends_with("-review-comment.log")
        })
        .map(|e| std::fs::read_to_string(e.path()).unwrap())
        .expect("the review comment ran");
    assert!(
        log.contains("posted https://github.com/acme/app/pull/7"),
        "{log}"
    );
    assert!(log.contains("review.md"), "{log}");
}

#[test]
fn a_failed_review_comment_doesnt_undo_the_ship() {
    let env = Env::initialized();
    bare_remote(&env);
    set_config(
        &env,
        "ship",
        &toml("git push -q origin {branch} && echo Opened https://github.com/acme/app/pull/7"),
    );
    set_config(
        &env,
        "review_comment",
        &toml("git ls-files missing-file --error-unmatch"),
    );
    let (id, _, _) = hallmarked_item(&env, "Retry webhooks");
    let step = ship_pass(&env);
    let what = step["what"].as_str().unwrap();
    assert!(what.contains("the review comment command"), "{what}");
    assert!(what.contains("review.md"), "{what}");
    assert_eq!(state(&env, &id), "closed");

    // Empty: no comment at all.
    let env = Env::initialized();
    bare_remote(&env);
    set_config(
        &env,
        "ship",
        &toml("git push -q origin {branch} && echo Opened https://github.com/acme/app/pull/7"),
    );
    set_config(&env, "review_comment", &toml(""));
    let (id, _, _) = hallmarked_item(&env, "Retry webhooks");
    assert_eq!(
        ship_pass(&env)["what"],
        format!("{id} shipped: https://github.com/acme/app/pull/7")
    );
}

/// Ships an item whose commit says `message` and returns the PR title the
/// ship command was given.
#[cfg(unix)]
fn shipped_title(message: Option<&str>, title: &str) -> String {
    let env = Env::initialized();
    bare_remote(&env);
    let out = env.root.join("title.txt");
    set_config(
        &env,
        "ship",
        &toml(&format!("printf '%s' {{title}} > '{}'", p(&out))),
    );
    hallmarked_item_with(&env, title, message);
    assert_eq!(ship_pass(&env)["progress"], "worked");
    std::fs::read_to_string(out).unwrap()
}

#[cfg(unix)]
#[test]
fn the_pr_title_takes_the_conventional_type_of_its_commits() {
    assert_eq!(
        shipped_title(Some("feat(retry): retry webhooks"), "Retry webhooks"),
        "feat: Retry webhooks"
    );
    assert_eq!(
        shipped_title(
            Some("fix: drop the old queue\n\nBREAKING CHANGE: no more v1"),
            "Drop v1"
        ),
        "fix!: Drop v1"
    );
    // A title that is already conventional, and commits that aren't.
    assert_eq!(
        shipped_title(Some("feat: x"), "docs: say so"),
        "docs: say so"
    );
    assert_eq!(shipped_title(None, "Retry webhooks"), "Retry webhooks");
}

#[test]
fn a_branch_that_moved_past_the_hallmark_is_held() {
    // Invariants `HallmarkMatchesHead` & `OnlyHallmarkedCommitShips`:
    // an unreviewed commit on top of a hallmarked HEAD must never ship.
    let env = Env::initialized();
    bare_remote(&env);
    set_config(&env, "ship", &toml("git push -q origin {branch}"));
    let (id, wt, _) = hallmarked_item(&env, "Retry webhooks");
    commit_file(&wt, "later.rs", "unreviewed");
    let step = ship_pass(&env);
    assert!(step["what"].as_str().unwrap().contains("held"), "{step}");
    let held = events(&env, &id, "held");
    assert_eq!(held[0]["kind"], "ship_failed");
    assert!(
        held[0]["reason"]
            .as_str()
            .unwrap()
            .contains("moved past the hallmark")
    );
    assert_eq!(state(&env, &id), "hallmarked");
    assert!(events(&env, &id, "shipped").is_empty());
    // Nothing was pushed, and the held item isn't retried on its own.
    assert_eq!(ship_pass(&env)["progress"], "idle");
    let inbox = env.hall(&env.repo, &["inbox"]);
    assert!(inbox.stdout.contains(&id), "{}", inbox.stdout);
}

#[test]
fn a_failing_ship_command_holds_the_item() {
    let env = Env::initialized();
    // No remote: the push fails.
    set_config(&env, "ship", &toml("git push -q origin {branch}"));
    let (id, _, _) = hallmarked_item(&env, "Retry webhooks");
    let step = ship_pass(&env);
    assert!(step["what"].as_str().unwrap().contains("held"), "{step}");
    let held = events(&env, &id, "held");
    assert_eq!(held[0]["kind"], "ship_failed");
    assert!(
        held[0]["reason"]
            .as_str()
            .unwrap()
            .starts_with("the ship command exited")
    );
    assert_eq!(state(&env, &id), "hallmarked");
}

/// One item through the whole loop: rejected once, fixed, approved, shipped.
fn a_full_loop(env: &Env) -> (String, String) {
    bare_remote(env);
    set_config(env, "ship", &toml("git push -q origin {branch}"));
    let (id, wt, _) = fixing_item(env, "Retry webhooks");
    commit_file(
        &wt,
        "retry.rs",
        "fn retry() {\n    lock();\n    deliver();\n}\n",
    );
    let r = env.hall(
        &wt,
        &["fixed", "F1", "--dispute", "F3", "--reason", "house style"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    approve(
        env,
        &id,
        &wt,
        2,
        vec![("F1", PriorStatus::Fixed), ("F3", PriorStatus::Withdrawn)],
        counts(0, 0, 1, 0),
    );
    assert_eq!(ship_pass(env)["progress"], "worked");
    // A second item, dropped.
    let (dropped, _) = env.new_item("Usage page");
    let r = env.hall(
        &env.repo,
        &["drop", &dropped, "--reason", "superseded by H-0001"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    (id, dropped)
}

#[test]
fn export_is_the_whole_record() {
    let env = Env::initialized();
    let (id, _) = a_full_loop(&env);
    let r = env.hall(&env.repo, &["export", &id]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let md = r.json["markdown"].as_str().unwrap().to_string();
    assert!(r.json["path"].as_str().unwrap().ends_with("export.md"));
    for s in [
        &format!("# {id} · Retry webhooks"),
        "| State | closed (Dispatch Dock) |",
        "| Rounds | 2 · 1 rejected |",
        "## Timeline",
        "fix submitted",
        "### Review, round 1 · changes requested",
        "**F1** major · correctness · `retry.rs:3` · Double delivery",
        "- claims fixed: F1",
        "- disputes F3: house style",
        "### Review, round 2 · approved",
        "- F1 fixed",
        "- F3 withdrawn",
        "| F2 | 1 | minor | evidence |",
        "## Hallmark",
        "Round 2 · reviewer claude-opus-5-5",
    ] {
        assert!(md.contains(s), "{s} in\n{md}");
    }
    // The headings are the contract; times and SHAs vary.
    let headings: Vec<String> = md
        .lines()
        .filter(|l| l.starts_with('#'))
        .map(|l| {
            l.split('`')
                .enumerate()
                .map(|(i, part)| {
                    let sha = part.len() == 7 && part.chars().all(|c| c.is_ascii_hexdigit());
                    if i % 2 == 1 && sha { "[sha]" } else { part }
                })
                .collect::<Vec<_>>()
                .join("`")
        })
        .collect();
    let mut v = scrub(&env, &r.json);
    v["markdown"] = json!(headings);
    assert_json_snapshot!("c_export", v);

    // --out writes elsewhere; the item comes from the worktree too.
    let out = env.root.join("record.md");
    let r = env.hall(&env.repo, &["export", &id, "--out", &out.to_string_lossy()]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(std::fs::read_to_string(&out).unwrap(), md);
}

#[test]
fn history_says_what_was_rejected_and_why() {
    let env = Env::initialized();
    let (id, dropped) = a_full_loop(&env);
    // Still in development: only with --all.
    env.new_item("CLI login flow");

    let r = env.hall(&env.repo, &["history"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let items = r.json["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    // Newest first: the drop came after the ship.
    assert_eq!(items[0]["id"], dropped.as_str());
    assert_eq!(items[0]["outcome"], "dropped");
    assert_eq!(items[1]["id"], id.as_str());
    assert_eq!(items[1]["outcome"], "closed");
    assert_eq!(items[1]["rejected"], 1);
    assert_eq!(
        items[1]["reasons"],
        json!(["F1 major correctness: Double delivery"])
    );
    assert_eq!(items[1]["blocking"][0]["status"], "fixed");
    assert_json_snapshot!("c_history", scrub(&env, &r.json), {
        ".items[].created_at" => "[time]",
        ".items[].state_since" => "[time]",
        ".items[].ended_at" => "[time]",
        ".items[].duration_secs" => "[secs]",
        ".items[].duration" => "[duration]",
        ".items[].sha" => "[sha]",
        ".items[].hallmark" => "[sha]",
    });

    let r = env.hall(&env.repo, &["history", "--rejected", "--since", "7d"]);
    let ids: Vec<&str> = r.json["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [id.as_str()]);
    let r = env.hall(&env.repo, &["history", "--lens", "security"]);
    assert_eq!(r.json["items"], json!([]));
    let r = env.hall(&env.repo, &["history", "--lens", "correctness"]);
    assert_eq!(r.json["items"].as_array().unwrap().len(), 1);
    let r = env.hall(&env.repo, &["history", "--all", "--limit", "1"]);
    assert_eq!(r.json["items"].as_array().unwrap().len(), 1);
    assert_eq!(r.json["total"], 3);
    let r = env.hall(&env.repo, &["history", "--lens", "vibes"]);
    assert_eq!(r.code, 2);
    assert_eq!(r.json["error"]["code"], "USAGE");
    let r = env.hall(&env.repo, &["history", "--since", "soon"]);
    assert_eq!(r.code, 2);
}

#[test]
fn stats_fold_rounds_findings_and_noise_from_the_journals() {
    let env = Env::initialized();
    let (id, _dropped) = a_full_loop(&env);
    // A live item counts only with --all.
    env.new_item("CLI login flow");

    let r = env.hall(&env.repo, &["stats"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let s = &r.json;
    assert_eq!(
        s["items"],
        json!({"counted": 2, "closed": 1, "dropped": 1, "merged": 0, "live": 0, "escalated": 0,
               "reverted": 0})
    );
    // One item: rejected once, approved by the second review, one fix.
    assert_eq!(s["reviews"]["reviewed"], 1);
    assert_eq!(s["reviews"]["approved"], 1);
    assert_eq!(s["reviews"]["reviews"], 2);
    assert_eq!(s["reviews"]["fixes"], 1);
    assert_eq!(s["reviews"]["checks_failed"], 0);
    assert_eq!(
        s["reviews"]["to_approval"],
        json!({"mean": 2.0, "median": 2.0, "one": 0, "one_pct": 0.0,
               "three_or_more": 0, "three_or_more_pct": 0.0})
    );
    // F1 fixed, F3 withdrawn on a dispute, F2 (minor) still open.
    let f = &s["findings"];
    assert_eq!(
        (f["raised"].as_u64(), f["major"].as_u64()),
        (Some(3), Some(1))
    );
    assert_eq!((f["minor"].as_u64(), f["nit"].as_u64()), (Some(1), Some(1)));
    assert_eq!(f["fixed"], 1);
    assert_eq!(f["withdrawn"], 1);
    assert_eq!(f["open"], 1);
    assert_eq!(f["noise_pct"], 33.33);
    assert_eq!(f["disputed"], 1);
    assert_eq!(f["disputes_upheld"], 1);
    assert_eq!(f["disputes_rejected"], 0);
    let lenses: Vec<(&str, u64, f64)> = f["by_lens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["lens"].as_str().unwrap(),
                l["raised"].as_u64().unwrap(),
                l["noise_pct"].as_f64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        lenses,
        [
            ("correctness", 1, 0.0),
            ("evidence", 1, 0.0),
            ("repo_rules", 1, 100.0)
        ]
    );
    assert_eq!(f["by_lens"][2]["withdrawn"], 1);
    assert_json_snapshot!("c_stats", scrub(&env, &r.json));
    assert!(
        r.json["next"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n == "hall history --rejected")
    );

    // --all counts the live item; --since narrows the window.
    let r = env.hall(&env.repo, &["stats", "--all"]);
    assert_eq!(r.json["items"]["counted"], 3);
    assert_eq!(r.json["items"]["live"], 1);
    assert_eq!(r.json["all"], true);
    let r = env.hall(&env.repo, &["stats", "--since", "7d"]);
    assert_eq!(r.json["items"]["counted"], 2);
    assert!(r.json["since"].is_string());
    let r = env.hall(&env.repo, &["stats", "--since", "soon"]);
    assert_eq!(r.code, 2);
    assert_eq!(r.json["error"]["code"], "USAGE");
    let _ = id;
}

#[test]
fn stats_count_escalations_failed_checks_and_rejected_disputes() {
    let env = Env::initialized();
    let (id, wt, _) = fixing_item(&env, "Retry webhooks");
    // The fixer disputes F1; the reviewer keeps it open, then it escalates.
    commit_file(&wt, "retry.rs", "fn retry() { lock(); }\n");
    let r = env.hall(
        &wt,
        &[
            "fixed",
            "F2",
            "--dispute",
            "F1",
            "--reason",
            "not reachable",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let sha = git(&wt, &["rev-parse", "HEAD"]);
    append(&env, &id, "assayer", checks(&sha, 2, false, vec![]));
    append(&env, &id, "assayer", checks(&sha, 2, true, vec![]));
    let mut v = verdict(
        &sha,
        2,
        vec![],
        vec![("F1", PriorStatus::Open), ("F2", PriorStatus::Fixed)],
        counts(0, 1, 0, 1),
    );
    if let hallmark::event::Body::Verdict { escalated, .. } = &mut v {
        *escalated = true;
    }
    append(&env, &id, "assayer", v);
    assert_eq!(
        env.hall(&env.repo, &["drop", &id, "--reason", "rethink"])
            .code,
        0
    );
    let r = env.hall(&env.repo, &["stats"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["items"]["escalated"], 1);
    assert_eq!(r.json["reviews"]["approved"], 0);
    assert_eq!(r.json["reviews"]["reviews"], 2);
    assert_eq!(r.json["reviews"]["checks_failed"], 1);
    assert_eq!(r.json["findings"]["disputed"], 1);
    assert_eq!(r.json["findings"]["disputes_rejected"], 1);
    assert_eq!(r.json["findings"]["open"], 2);
    assert_eq!(r.json["findings"]["fixed"], 1);
}

#[test]
fn stats_leave_a_dispute_no_review_ruled_on_out_of_rejected() {
    let env = Env::initialized();
    let (id, wt, _) = fixing_item(&env, "Retry webhooks");
    commit_file(&wt, "retry.rs", "fn retry() { lock(); }\n");
    let r = env.hall(
        &wt,
        &[
            "fixed",
            "F2",
            "--dispute",
            "F1",
            "--reason",
            "not reachable",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    // Dropped before the next review: nobody ruled on the dispute.
    assert_eq!(
        env.hall(&env.repo, &["drop", &id, "--reason", "rethink"])
            .code,
        0
    );
    let r = env.hall(&env.repo, &["stats"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let f = &r.json["findings"];
    assert_eq!(f["disputed"], 1);
    assert_eq!(f["disputes_rejected"], 0);
    assert_eq!(f["disputes_upheld"], 0);
    assert_eq!(f["disputes_pending"], 1);
}

#[test]
fn threads_follow_a_finding_from_the_question_to_the_ruling() {
    let env = Env::initialized();
    let (id, wt, _) = fixing_item(&env, "Retry webhooks");
    commit_file(&wt, "retry.rs", "fn retry() { lock(); }\n");
    let r = env.hall(
        &wt,
        &[
            "fixed",
            "F2",
            "--dispute",
            "F1",
            "--reason",
            "not reachable",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);

    // Before the next review: F1 and F2 are answered, F3 is still open.
    let r = env.hall(&env.repo, &["threads", &id]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["item"], id.as_str());
    assert_eq!(r.json["tally"]["answered"], 2);
    assert_eq!(r.json["tally"]["open"], 1);
    let ids: Vec<&str> = r.json["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    for f in ["F1", "F2", "F3"] {
        assert!(ids.contains(&format!("{id}/{f}").as_str()), "{ids:?}");
    }
    assert!(
        r.json["threads"][0].get("posts").is_none(),
        "the list has no posts"
    );

    let sha = git(&wt, &["rev-parse", "HEAD"]);
    append(&env, &id, "assayer", checks(&sha, 2, true, vec![]));
    append(
        &env,
        &id,
        "assayer",
        verdict(
            &sha,
            2,
            vec![],
            vec![
                ("F1", PriorStatus::Withdrawn),
                ("F2", PriorStatus::Fixed),
                ("F3", PriorStatus::Open),
            ],
            counts(0, 0, 0, 1),
        ),
    );

    // The dispute was upheld: its answer is accepted and the ruling says so.
    let r = env.hall(&env.repo, &["threads", &format!("{id}/F1")]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["status"], "withdrawn");
    assert_eq!(r.json["kind"], "finding");
    let posts = r.json["posts"].as_array().unwrap();
    let shape: Vec<(&str, &str)> = posts
        .iter()
        .map(|p| (p["kind"].as_str().unwrap(), p["author"].as_str().unwrap()))
        .collect();
    assert_eq!(shape[0].0, "question");
    assert!(shape[0].1.starts_with("reviewer"), "{shape:?}");
    assert_eq!(shape[1], ("answer", "you"));
    assert_eq!(posts[1]["body"], "Disputed: not reachable");
    assert_eq!(posts[1]["accepted"], true);
    assert_eq!(shape.last().unwrap().0, "ruling");
    assert_eq!(posts.last().unwrap()["body"], "Dispute upheld: withdrawn.");

    // The fix was accepted.
    let r = env.hall(&env.repo, &["threads", &format!("{id}/F2")]);
    assert_eq!(r.json["status"], "resolved");
    assert_eq!(r.json["posts"][1]["accepted"], true);

    // Filters, across items.
    let r = env.hall(&env.repo, &["threads", "--status", "open,answered"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["total"], 1);
    assert_eq!(r.json["threads"][0]["id"], format!("{id}/F3"));
    let r = env.hall(&env.repo, &["threads", "--kind", "question"]);
    assert_eq!(r.json["total"], 0);

    // The item ends with F3 open: the thread is closed, not live.
    assert_eq!(
        env.hall(&env.repo, &["drop", &id, "--reason", "rethink"])
            .code,
        0
    );
    let r = env.hall(&env.repo, &["threads", &format!("{id}/F3")]);
    assert_eq!(r.json["status"], "closed");

    // Errors.
    let r = env.hall(&env.repo, &["threads", &format!("{id}/F9")]);
    assert_eq!(r.code, 3);
    assert_eq!(r.json["error"]["code"], "THREAD_NOT_FOUND");
    let r = env.hall(&env.repo, &["threads", "--status", "maybe"]);
    assert_eq!(r.code, 2);
    assert_eq!(r.json["error"]["code"], "USAGE");
}

#[test]
fn findings_from_both_rounds_are_tracked_for_history() {
    // A blocker raised in round 2 counts as a reason too.
    let env = Env::initialized();
    let (id, wt, _) = fixing_item(&env, "Retry webhooks");
    commit_file(&wt, "retry.rs", "fn retry() { lock(); }\n");
    assert_eq!(env.hall(&wt, &["fixed", "F1"]).code, 0);
    let sha = git(&wt, &["rev-parse", "HEAD"]);
    append(&env, &id, "assayer", checks(&sha, 2, true, vec![]));
    append(
        &env,
        &id,
        "assayer",
        verdict(
            &sha,
            2,
            vec![finding(
                "F4",
                2,
                Severity::Blocker,
                Lens::SecurityTenancy,
                "Reads another tenant's webhook",
            )],
            vec![("F1", PriorStatus::Fixed)],
            counts(1, 0, 1, 1),
        ),
    );
    assert_eq!(
        env.hall(&env.repo, &["drop", &id, "--reason", "rethink"])
            .code,
        0
    );
    let r = env.hall(&env.repo, &["history", "--lens", "security"]);
    let row = &r.json["items"][0];
    assert_eq!(row["rejected"], 2);
    assert_eq!(
        row["reasons"],
        json!(["F4 blocker security_tenancy: Reads another tenant's webhook"])
    );
}

#[test]
fn the_description_says_the_risk_tier_of_the_paths_it_touches() {
    let env = Env::initialized();
    bare_remote(&env);
    set_config(&env, "ship", &toml("git push -q -u origin {branch}"));
    set_config(&env, "merge.mode", &toml("auto"));
    set_config(&env, "merge.one_approval", "[\"retry.rs\"]");
    let (id, _, _) = hallmarked_item(&env, "Retry webhooks");
    assert_eq!(ship_pass(&env)["progress"], "worked");
    let body = std::fs::read_to_string(item_file(&env, &id, "pr-body.md")).unwrap();
    assert!(
        body.contains(
            "## Risk\n\nNeeds 1 approval from people before it merges: touches `retry.rs` (`[merge] one_approval`).\n"
        ),
        "{body}"
    );
    // The comment posted on every ship and update says it, too.
    let comment = std::fs::read_to_string(item_file(&env, &id, "review.md")).unwrap();
    assert!(
        comment.contains("**Risk**: Needs 1 approval from people"),
        "{comment}"
    );
}

#[test]
fn the_reviewers_reason_for_a_person_is_in_the_risk() {
    let env = Env::initialized();
    bare_remote(&env);
    set_config(&env, "ship", &toml("git push -q -u origin {branch}"));
    // The reviewer's word rides on the approving verdict, before the hallmark.
    let (id, _, _) = hallmarked_item_asking(
        &env,
        "Retry webhooks",
        None,
        Some("it changes what the updater downloads"),
    );
    assert_eq!(ship_pass(&env)["progress"], "worked");
    let body = std::fs::read_to_string(item_file(&env, &id, "pr-body.md")).unwrap();
    assert!(
        body.contains(
            "The reviewer asked for a person's approval: it changes what the updater downloads"
        ),
        "{body}"
    );
}

#[test]
fn a_gh_hallmark_cant_find_is_never_run() {
    // The tests point HALL_GH at a missing file: the default comment
    // command must not reach for another gh on PATH.
    let env = Env::initialized();
    bare_remote(&env);
    set_config(
        &env,
        "ship",
        &toml("git push -q origin {branch} && echo Opened https://github.com/acme/app/pull/7"),
    );
    let (id, _, _) = hallmarked_item(&env, "Retry webhooks");
    let what = ship_pass(&env)["what"].as_str().unwrap().to_string();
    assert!(
        what.contains("gh wasn't found, so the review is in"),
        "{what}"
    );
    assert_eq!(state(&env, &id), "closed");
}

#[test]
fn the_review_comment_says_how_each_finding_was_settled() {
    let env = Env::initialized();
    bare_remote(&env);
    set_config(&env, "ship", &toml("git push -q -u origin {branch}"));
    let (id, wt, _) = fixing_item(&env, "Retry webhooks");
    commit_file(&wt, "retry.rs", "fn retry() { lock(); }\n");
    let fixed = git(&wt, &["rev-parse", "HEAD"]);
    let r = env.hall(
        &wt,
        &[
            "fixed",
            "F1",
            "--dispute",
            "F3",
            "--reason",
            "The name follows the module's convention",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    approve(
        &env,
        &id,
        &wt,
        2,
        vec![("F1", PriorStatus::Fixed), ("F3", PriorStatus::Withdrawn)],
        counts(0, 0, 1, 0),
    );
    assert_eq!(ship_pass(&env)["progress"], "worked");
    let review = std::fs::read_to_string(item_file(&env, &id, "review.md")).unwrap();
    let short = &fixed[..7];
    for s in [
        "after 1 rejected review",
        // Open first, then the settled ones by severity.
        "- **F2** minor · evidence · `retry.rs:3` · No retry test\n  - Still open (minor rides along).",
        &format!(
            "- **F1** major · correctness · `retry.rs:3` · Double delivery\n  - Fixed in `{short}`, confirmed in round 2."
        ),
        "- **F3** nit · repo_rules · `retry.rs:3` · Name the constant\n  - Withdrawn in round 2.\n  - Disputed by the fixer: The name follows the module's convention",
        "- `cargo test` passed (3.1s)",
    ] {
        assert!(review.contains(s), "{s}\nin\n{review}");
    }
    assert!(review.find("**F2**").unwrap() < review.find("**F1**").unwrap());
    let body = std::fs::read_to_string(item_file(&env, &id, "pr-body.md")).unwrap();
    for s in ["F1", "F2", "F3", "Hallmarked", "3.1s"] {
        assert!(!body.contains(s), "{s} in the description:\n{body}");
    }
    // The gates that passed are Testing, not review.
    assert!(
        body.contains("## Testing\n\nThe repository's gates passed on this commit: `cargo test`."),
        "{body}"
    );
}

#[test]
fn export_includes_what_each_run_did() {
    let env = Env::initialized();
    let (id, _) = env.new_item("Retry webhooks");
    let runs = item_file(&env, &id, "runs");
    std::fs::create_dir_all(&runs).unwrap();
    // The fixture's run began here; a resume command cds only into a
    // directory that exists.
    crate::common::make_spike_dir(&env);
    // An older run's result, then a stream that timed out (ADR 0041).
    std::fs::write(
        runs.join("20261012T213749-reviewer.json"),
        crate::common::fixture("claude/print_result.json"),
    )
    .unwrap();
    let end = hallmark::trace::RunEnd {
        t: "2026-10-12T21:51:50Z".parse().unwrap(),
        ..hallmark::trace::RunEnd::new(4_000, None, Some("timed out".into()))
    };
    std::fs::write(
        runs.join("20261012T215146-fixer.jsonl"),
        crate::common::fixture("claude/stream.jsonl") + &end.line(),
    )
    .unwrap();
    // Prompts and stderr are not runs.
    std::fs::write(runs.join("20261012T213749-reviewer-r1.prompt.md"), "x").unwrap();

    let r = env.hall(&env.repo, &["export", &id]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let md = r.json["markdown"].as_str().unwrap();
    let section = md
        .split_once("\n## Runs\n")
        .map(|(_, rest)| rest)
        .unwrap_or_else(|| panic!("no runs section in\n{md}"));
    insta::assert_snapshot!(section.replace(&p(&env.root), "[root]"));
}

//! The Front Desk's plan, parallel parts, `hall merge` and follow-up items
//! (workstream H, ADR 0024). Every model run is the fake runner.

use std::path::{Path, PathBuf};

use crate::common::{Env, Reply, commit_file, fixture, git, p};
use insta::assert_json_snapshot;
use serde_json::{Value, json};

const REQUEST: &str = "Add retries to the API client and a status banner to the web app";

/// Replaces the temp directory with `[root]` everywhere.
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
            ".children[].created_at" => "[time]",
            ".children[].state_since" => "[time]",
            ".parent.created_at" => "[time]",
            ".parent.state_since" => "[time]",
        });
    };
}

fn part(title: &str, request: &str, paths: &[&str]) -> Value {
    json!({"title": title, "request": request, "paths": paths})
}

/// The Product Manager's story for `REQUEST`.
fn story() -> Value {
    json!({"role": "pm", "structured": {
        "title": REQUEST,
        "criteria": ["a failed API call is retried with backoff", "the web app shows a status banner"],
        "priority": "next",
        "duplicate_of": "",
        "reason": "Normal work."
    }})
}

/// The Lead's answer.
fn lead(decision: &str, target: &str, estimate: u64, paths: &[&str], reason: &str) -> Value {
    json!({"role": "intake", "structured": {
        "decision": decision, "target": target, "parallel": false, "parts": [],
        "paths": paths, "estimate_lines": estimate, "reason": reason
    }})
}

fn split_plan() -> Value {
    json!([story(), {"role": "intake", "structured": {
        "decision": "new",
        "target": "",
        "parallel": true,
        "reason": "The API client and the web app share no files.",
        "parts": [
            part("API client retries", "Retry failed API calls with backoff in api/.", &["api/"]),
            part("Web status banner", "Show a status banner in web/.", &["web/**"]),
        ],
        "paths": ["api/", "web/"],
        "estimate_lines": 120
    }}])
}

/// A repo with `api/` and `web/`, split into parent H-0001 and children
/// H-0002 (api) and H-0003 (web).
fn split(env: &Env) -> Reply {
    std::fs::create_dir_all(env.repo.join("api")).unwrap();
    std::fs::create_dir_all(env.repo.join("web")).unwrap();
    std::fs::write(env.repo.join("api/client.rs"), "fn call() {}\n").unwrap();
    std::fs::write(env.repo.join("web/app.ts"), "export {}\n").unwrap();
    git(&env.repo, &["add", "."]);
    git(&env.repo, &["commit", "-q", "-m", "api and web"]);
    let script = env.script(split_plan());
    let r = env.hall_fake(&env.repo, &script, &["new", REQUEST]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    r
}

fn wt(r: &Reply, i: usize) -> PathBuf {
    PathBuf::from(r.json["children"][i]["worktree"].as_str().unwrap())
}

fn events<'a>(journal: &'a [Value], kind: &str) -> Vec<&'a Value> {
    journal.iter().filter(|e| e["event"] == kind).collect()
}

#[test]
fn a_split_request_becomes_a_parent_and_children() {
    let env = Env::initialized();
    let r = split(&env);
    let j = &r.json;
    assert_eq!(j["id"], "H-0001");
    assert_eq!(j["plan"]["parallel"], true, "{}", r.stdout);
    assert_eq!(j["plan"]["ran"], true);
    let kids = j["children"].as_array().unwrap();
    assert_eq!(kids.len(), 2);
    assert_eq!(kids[0]["id"], "H-0002");
    assert_eq!(kids[1]["id"], "H-0003");
    assert_eq!(kids[0]["branch"], "hm/H-0002-api-client-retries");
    assert_eq!(kids[0]["paths"], json!(["api"]));
    assert!(
        kids[1]["request"]
            .as_str()
            .unwrap()
            .contains("status banner")
    );
    for i in 0..2 {
        let w = wt(&r, i);
        assert!(w.join("api/client.rs").is_file(), "{}", w.display());
        // Each child branch starts at its parent's tip.
        assert_eq!(
            git(&w, &["rev-parse", "HEAD"]),
            git(
                &env.repo,
                &["rev-parse", "hm/H-0001-add-retries-to-the-api-client-and-a"]
            )
        );
    }
    // The orchestrator is told exactly what to do.
    let next: Vec<&str> = j["next"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(next.iter().any(|n| n.contains("subagent")));
    assert!(next.contains(&"hall merge H-0002 (when its subagent is done)"));
    assert!(next.contains(&"hall ready H-0001"));

    let parent = env.journal("H-0001");
    let planned = events(&parent, "planned");
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0]["parallel"], true);
    assert_eq!(planned[0]["children"], json!(["H-0002", "H-0003"]));
    assert_eq!(parent[0]["request"], REQUEST);
    // The parent carries the Product Manager's criteria; the parts don't.
    assert_eq!(
        parent[0]["criteria"],
        json!([
            "a failed API call is retried with backoff",
            "the web app shows a status banner"
        ])
    );
    assert_eq!(j["plan"]["criteria"], parent[0]["criteria"]);
    assert_eq!(j["plan"]["priority"], "next");
    assert_eq!(j["plan"]["decision"], "new");
    assert_eq!(planned[0]["decision"], "new");
    let child = env.journal("H-0002");
    assert_eq!(child[0]["event"], "created");
    assert_eq!(child[0]["parent"], "H-0001");
    assert!(child[0].get("criteria").is_none(), "{}", child[0]);
    // Both planning runs are kept with the parent, as streams that ended.
    let runs = env.repo.join(".git/hallmark/items/H-0001/runs");
    assert_eq!(std::fs::read_dir(&runs).unwrap().count(), 2);
    let run = hallmark::trace::runs_in(&runs).unwrap();
    let mut roles: Vec<&str> = run.iter().map(|r| r.role.as_str()).collect();
    roles.sort();
    assert_eq!(roles, ["intake", "pm"]);
    for r in &run {
        assert!(r.streamed, "{run:?}");
        let (_, info) = hallmark::trace::read(&r.path).unwrap();
        assert!(info.ended && info.failure.is_none(), "{info:?}");
        assert_eq!(info.session_id.as_deref(), Some("fake-session"));
    }

    // Two headless runs, the Product Manager's first. Nothing else was open,
    // so both take the fast path's model.
    let calls = env.fake_calls();
    assert_eq!(calls.len(), 2);
    let pm = &calls[0];
    assert_eq!(pm["role"], "pm");
    assert_eq!(pm["room"], "front");
    assert_eq!(pm["agent"], "hallmark:pm");
    assert_eq!(pm["model"], "haiku");
    assert!(pm["json_schema"].as_str().unwrap().contains("criteria"));
    assert!(pm["prompt"].as_str().unwrap().contains(REQUEST));
    assert!(pm["prompt"].as_str().unwrap().contains("No open items."));
    crate::common::assert_confined(pm);
    // The Lead: the intake agent, its schema, read-only tools, no hooks.
    let c = &calls[1];
    assert!(
        c["prompt"]
            .as_str()
            .unwrap()
            .contains("criterion: the web app shows a status banner"),
        "the Lead sees the story"
    );
    assert_eq!(c["role"], "intake");
    assert_eq!(c["room"], "front");
    assert_eq!(c["agent"], "hallmark:intake");
    assert_eq!(c["model"], "haiku");
    assert_eq!(c["timeout_secs"], 180);
    assert_eq!(
        c["allowed_tools"],
        json!(["Read", "Grep", "Glob", "StructuredOutput"])
    );
    assert!(c["json_schema"].as_str().unwrap().contains("parallel"));
    assert!(c["prompt"].as_str().unwrap().contains(REQUEST));
    crate::common::assert_confined(c);
    assert!(c["prompt"].as_str().unwrap().contains("api/ (1 files)"));
    assert!(
        c["env"]
            .as_array()
            .unwrap()
            .contains(&json!(["HALL_NO_HOOKS", "1"]))
    );
    // Both runs' usage is booked to the Front Desk, at the repo level.
    let usage = events(&env.repo_journal(), "usage")
        .into_iter()
        .filter(|e| e["room"] == "front")
        .count();
    assert_eq!(usage, 2);

    // The daemon never picks up children; status shows all three.
    let st = env.hall(&env.repo, &["status"]);
    assert_eq!(
        st.json["items"].as_array().unwrap().len(),
        3,
        "{}",
        st.stdout
    );

    snap!("intake_split_new", scrub(&env, j));
}

#[test]
fn a_plan_that_keeps_one_item() {
    let env = Env::initialized();
    let script = env.script(json!([{"role": "intake", "structured": {
        "parallel": false, "reason": "One feature in one module.", "parts": []
    }}]));
    let r = env.hall_fake(&env.repo, &script, &["new", "Fix the login redirect"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["plan"]["parallel"], false);
    assert_eq!(r.json["plan"]["reason"], "One feature in one module.");
    assert!(r.json.get("children").is_none());
    let planned = env.journal("H-0001");
    let planned = events(&planned, "planned");
    assert_eq!(planned[0]["parallel"], false);
    assert_eq!(planned[0]["children"], json!([]));
}

#[test]
fn an_overlapping_plan_stays_one_item() {
    let env = Env::initialized();
    let script = env.script(json!([{"role": "intake", "structured": {
        "parallel": true, "reason": "two parts",
        "parts": [
            part("Server", "server work", &["src/server", "Cargo.toml"]),
            part("Client", "client work", &["src/client", "Cargo.toml"]),
        ]
    }}]));
    let r = env.hall_fake(&env.repo, &script, &["new", REQUEST]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["plan"]["parallel"], false);
    assert!(
        r.json["plan"]["reason"]
            .as_str()
            .unwrap()
            .contains("overlap"),
        "{}",
        r.stdout
    );
    assert!(r.json.get("children").is_none());
    assert!(!env.repo.join(".git/hallmark/items/H-0002").exists());
}

#[test]
fn a_single_part_or_too_many_parts_stay_one_item() {
    let env = Env::initialized();
    let parts: Vec<Value> = (0..5)
        .map(|i| part(&format!("Part {i}"), "work", &[format!("dir{i}").as_str()]))
        .collect();
    let script = env.script(json!([
        {"role": "intake", "structured": {"parallel": true, "reason": "x", "parts": [parts[0]]}},
        {"role": "intake", "structured": {"parallel": true, "reason": "x", "parts": parts}},
    ]));
    let one = env.hall_fake(&env.repo, &script, &["new", "first request"]);
    assert!(
        one.json["plan"]["reason"]
            .as_str()
            .unwrap()
            .contains("fewer than 2")
    );
    let many = env.hall_fake(&env.repo, &script, &["new", "second request"]);
    assert!(
        many.json["plan"]["reason"]
            .as_str()
            .unwrap()
            .contains("max_parts (4)"),
        "{}",
        many.stdout
    );
    assert_eq!(many.json["id"], "H-0002");
}

#[test]
fn intake_fails_open() {
    let env = Env::initialized();
    let script = env.script(json!([story(), {"role": "intake", "fail": "error"}]));
    let r = env.hall_fake(&env.repo, &script, &["new", REQUEST]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["id"], "H-0001");
    assert_eq!(r.json["plan"]["parallel"], false);
    assert!(
        r.json["plan"]["reason"]
            .as_str()
            .unwrap()
            .starts_with("the Lead's run failed"),
        "{}",
        r.stdout
    );
    let failed = env.repo_journal();
    let failed = events(&failed, "run_failed");
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["role"], "intake");
    // An ordinary failure doesn't pause the loop.
    assert!(daemon_state(&env)["paused"].is_null());

    // A schema run without structured output fails open too.
    let script = env.script(json!([{"role": "intake", "result": "I think so"}]));
    let r = env.hall_fake(&env.repo, &script, &["new", "another request"]);
    assert_eq!(r.code, 0);
    assert_eq!(r.json["plan"]["parallel"], false);
}

fn daemon_state(env: &Env) -> Value {
    match std::fs::read_to_string(env.home.join("daemon").join("state.json")) {
        Ok(s) => serde_json::from_str(&s).unwrap(),
        Err(_) => json!({}),
    }
}

#[test]
fn a_rate_limited_front_desk_pauses_the_loop_and_keeps_one_item() {
    let env = Env::initialized();
    let script = env.script(json!([story(), {"role": "intake", "fail": "rate_limit"}]));
    let r = env.hall_fake(&env.repo, &script, &["new", REQUEST]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["id"], "H-0001");
    assert_eq!(r.json["plan"]["parallel"], false);
    let reason = r.json["plan"]["reason"].as_str().unwrap();
    assert!(reason.starts_with("the Lead's run failed"), "{reason}");
    assert!(reason.contains("to plan it again, `hall drop`"), "{reason}");
    let st = daemon_state(&env);
    let paused = &st["paused"];
    assert!(
        paused["reason"].as_str().unwrap().contains("Front Desk"),
        "{st}"
    );
    assert!(paused["until"].is_string(), "{st}");
    let journal = env.repo_journal();
    assert_eq!(events(&journal, "paused").len(), 1);
    assert!(events(&journal, "run_failed").is_empty());
}

#[test]
fn without_claude_intake_is_skipped() {
    let env = Env::initialized();
    let r = env.hall(&env.repo, &["new", REQUEST]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["plan"]["ran"], false);
    assert_eq!(
        r.json["plan"]["reason"],
        "the Front Desk did not run: claude was not found"
    );
    // Nothing recorded: no run was made.
    assert!(events(&env.journal("H-0001"), "planned").is_empty());
    assert!(events(&env.repo_journal(), "run_failed").is_empty());
}

#[test]
fn no_split_and_titles_make_no_call() {
    let env = Env::initialized();
    let script = env.script(split_plan());
    let r = env.hall_fake(&env.repo, &script, &["new", REQUEST, "--no-split"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(r.json.get("plan").is_none());
    let r = env.hall_fake(&env.repo, &script, &["new", "--title", "Small fix"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(env.fake_calls().is_empty());
}

#[test]
fn split_off_in_config_makes_no_call() {
    let env = Env::initialized();
    let cfg = env.repo.join(".hallmark.toml");
    let text = std::fs::read_to_string(&cfg).unwrap();
    std::fs::write(&cfg, format!("{text}\n[intake]\nsplit = \"off\"\n")).unwrap();
    let script = env.script(split_plan());
    let r = env.hall_fake(&env.repo, &script, &["new", REQUEST]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(r.json.get("plan").is_none());
    assert!(env.fake_calls().is_empty());
}

#[test]
fn a_configured_intake_model_wins_on_the_fast_path() {
    let env = Env::initialized();
    let cfg = env.repo.join(".hallmark.toml");
    let text = std::fs::read_to_string(&cfg).unwrap();
    let extra = "\n[budget.intake]\nmodel = \"opus\"\n";
    std::fs::write(&cfg, format!("{text}{extra}")).unwrap();
    let script = env.script(split_plan());
    let r = env.hall_fake(&env.repo, &script, &["new", REQUEST]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    // Nothing else is open, yet the table's model beats `intake_fast_model`.
    let calls = env.fake_calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["model"], "opus");
    assert_eq!(calls[1]["model"], "opus");
}

#[test]
fn merging_a_child_closes_it_into_the_parent() {
    let env = Env::initialized();
    let r = split(&env);
    let parent_wt = PathBuf::from(r.json["worktree"].as_str().unwrap());
    let api = wt(&r, 0);
    commit_file(&api, "api/retry.rs", "fn retry() {}\n");

    let m = env.hall(&env.repo, &["merge", "H-0002"]);
    assert_eq!(m.code, 0, "{}", m.stdout);
    assert_eq!(m.json["id"], "H-0002");
    assert_eq!(m.json["state"], "closed");
    assert_eq!(m.json["changed"], true);
    assert_eq!(m.json["worktree_removed"], true);
    assert_eq!(m.json["open_children"], json!(["H-0003"]));
    assert_eq!(m.json["parent"]["id"], "H-0001");
    let sha = m.json["sha"].as_str().unwrap().to_string();
    assert_eq!(git(&parent_wt, &["rev-parse", "HEAD"]), sha);
    assert_eq!(
        git(&parent_wt, &["log", "-1", "--format=%s"]),
        "Merge H-0002: API client retries"
    );
    assert!(parent_wt.join("api/retry.rs").is_file());
    assert!(!api.exists(), "the child's worktree is removed");
    git(
        &env.repo,
        &["rev-parse", "--verify", "hm/H-0002-api-client-retries"],
    );

    let child = env.journal("H-0002");
    let merged = events(&child, "merged");
    assert_eq!(merged[0]["into"], "H-0001");
    assert_eq!(merged[0]["sha"], sha.as_str());
    let parent = env.journal("H-0001");
    assert_eq!(events(&parent, "child_merged")[0]["child"], "H-0002");
    snap!("intake_merge", scrub(&env, &m.json));

    // Repeating it is safe.
    let again = env.hall(&env.repo, &["merge", "H-0002"]);
    assert_eq!(again.code, 0, "{}", again.stdout);
    assert_eq!(again.json["changed"], false);
    assert_eq!(again.json["sha"], sha.as_str());
    assert_eq!(events(&env.journal("H-0001"), "child_merged").len(), 1);
    assert_eq!(events(&env.journal("H-0002"), "merged").len(), 1);
}

#[test]
fn a_conflicting_merge_records_nothing() {
    let env = Env::initialized();
    let r = split(&env);
    let parent_wt = PathBuf::from(r.json["worktree"].as_str().unwrap());
    commit_file(&wt(&r, 0), "README.md", "# api\n");
    commit_file(&wt(&r, 1), "README.md", "# web\n");
    assert_eq!(env.hall(&env.repo, &["merge", "H-0002"]).code, 0);
    let before = git(&parent_wt, &["rev-parse", "HEAD"]);

    let m = env.hall(&env.repo, &["merge", "H-0003"]);
    assert_eq!(m.code, 4, "{}", m.stdout);
    assert_eq!(m.json["error"]["code"], "MERGE_CONFLICT");
    assert!(
        m.json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("README.md")
    );
    let next = m.json["error"]["next"].to_string();
    assert!(next.contains("merge hm/H-0001-"), "{next}");
    assert!(next.contains("hall merge H-0003"), "{next}");
    // The merge was aborted: the parent is untouched and clean.
    assert_eq!(git(&parent_wt, &["rev-parse", "HEAD"]), before);
    assert_eq!(git(&parent_wt, &["status", "--porcelain"]), "");
    assert!(events(&env.journal("H-0003"), "merged").is_empty());
    assert_eq!(events(&env.journal("H-0001"), "child_merged").len(), 1);
    let st = env.hall(&env.repo, &["status", "H-0003"]);
    assert_eq!(st.json["state"], "development", "{}", st.stdout);

    // Resolving in the child as told, then merging again, works.
    let child_wt = wt(&r, 1);
    let out = std::process::Command::new("git")
        .current_dir(&child_wt)
        .env("GIT_AUTHOR_NAME", "Hallmark Test")
        .env("GIT_AUTHOR_EMAIL", "test@hallmark.invalid")
        .env("GIT_COMMITTER_NAME", "Hallmark Test")
        .env("GIT_COMMITTER_EMAIL", "test@hallmark.invalid")
        .args([
            "merge",
            "-q",
            "hm/H-0001-add-retries-to-the-api-client-and-a",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success(), "the child sees the same conflict");
    std::fs::write(child_wt.join("README.md"), "# api and web\n").unwrap();
    git(&child_wt, &["add", "-A"]);
    git(&child_wt, &["commit", "-q", "--no-edit"]);
    let m = env.hall(&env.repo, &["merge", "H-0003"]);
    assert_eq!(m.code, 0, "{}", m.stdout);
    assert_eq!(m.json["open_children"], json!([]));
    assert_eq!(
        // Windows checkouts may turn LF into CRLF.
        std::fs::read_to_string(parent_wt.join("README.md"))
            .unwrap()
            .replace("\r\n", "\n"),
        "# api and web\n"
    );
}

#[test]
fn the_parent_goes_to_review_only_when_every_child_is_in() {
    let env = Env::initialized();
    let r = split(&env);
    let r1 = env.hall(&env.repo, &["ready", "H-0001"]);
    assert_eq!(r1.code, 4, "{}", r1.stdout);
    assert_eq!(r1.json["error"]["code"], "CHILDREN_OPEN");
    let next = r1.json["error"]["next"].to_string();
    assert!(next.contains("hall merge H-0002") && next.contains("hall drop H-0003"));

    // A child never goes to review itself.
    let c = env.hall(&wt(&r, 0), &["ready"]);
    assert_eq!(c.code, 4, "{}", c.stdout);
    assert_eq!(c.json["error"]["code"], "WRONG_STATE");
    assert!(
        c.json["error"]["next"]
            .to_string()
            .contains("hall merge H-0002")
    );
    // But it can say it looks done, and its hints point at merging.
    let pr = env.hall(
        &wt(&r, 0),
        &["propose-ready", "--ask", "--summary", "retries in place"],
    );
    assert_eq!(pr.code, 0, "{}", pr.stdout);
    assert_eq!(pr.json["state"], "awaiting_you");
    assert_eq!(pr.json["next"][0], "hall merge H-0002");

    // The parent can't be dropped while its parts are open.
    let d = env.hall(&env.repo, &["drop", "H-0001", "--reason", "nah"]);
    assert_eq!(d.json["error"]["code"], "CHILDREN_OPEN", "{}", d.stdout);

    commit_file(&wt(&r, 0), "api/retry.rs", "fn retry() {}\n");
    assert_eq!(env.hall(&env.repo, &["merge", "H-0002"]).code, 0);
    let d = env.hall(&env.repo, &["drop", "H-0003", "--reason", "not needed"]);
    assert_eq!(d.code, 0, "{}", d.stdout);
    let ok = env.hall(&env.repo, &["ready", "H-0001"]);
    assert_eq!(ok.code, 0, "{}", ok.stdout);
    assert_eq!(ok.json["state"], "checks");
}

#[test]
fn merge_refuses_items_without_a_parent_and_dirty_parts() {
    let env = Env::initialized();
    let r = split(&env);
    let (id, _) = env.new_item("Standalone");
    let m = env.hall(&env.repo, &["merge", &id]);
    assert_eq!(m.code, 4, "{}", m.stdout);
    assert_eq!(m.json["error"]["code"], "WRONG_STATE");

    let api = wt(&r, 0);
    commit_file(&api, "api/retry.rs", "fn retry() {}\n");
    std::fs::write(api.join("api/retry.rs"), "fn retry() { todo!() }\n").unwrap();
    let m = env.hall(&env.repo, &["merge", "H-0003"]);
    assert_eq!(
        m.code, 0,
        "a part with no commits merges as is: {}",
        m.stdout
    );
    let m = env.hall(&api, &["merge"]);
    assert_eq!(m.code, 4, "{}", m.stdout);
    assert_eq!(m.json["error"]["code"], "DIRTY_WORKTREE");
}

#[test]
fn a_part_can_be_added_by_hand() {
    let env = Env::initialized();
    let (parent, parent_wt) = env.new_item("Big change");
    commit_file(&parent_wt, "base.txt", "from the parent\n");
    let r = env.hall(&env.repo, &["new", "--title", "Docs", "--parent", &parent]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["parent"], parent.as_str());
    assert!(r.json.get("plan").is_none(), "no intake for a part");
    assert_eq!(r.json["next"][1], "hall merge H-0002", "{}", r.stdout);
    let child_wt = PathBuf::from(r.json["worktree"].as_str().unwrap());
    assert!(
        child_wt.join("base.txt").is_file(),
        "starts at the parent's tip"
    );
    assert_eq!(env.journal("H-0002")[0]["parent"], "H-0001");

    // Parts don't nest, and only a parent in development takes new parts.
    let r = env.hall(
        &env.repo,
        &["new", "--title", "Deeper", "--parent", "H-0002"],
    );
    assert_eq!(r.json["error"]["code"], "WRONG_STATE", "{}", r.stdout);
    let (other, other_wt) = env.new_item("Other");
    commit_file(&other_wt, "x.txt", "x");
    env.hall(
        &env.repo,
        &["propose-ready", "--ask", &other, "--summary", "done"],
    );
    let r = env.hall(&env.repo, &["new", "--title", "Late", "--parent", &other]);
    assert_eq!(r.json["error"]["code"], "WRONG_STATE", "{}", r.stdout);
}

#[test]
fn editing_a_part_binds_the_session_to_the_parent() {
    let env = Env::initialized();
    let r = split(&env);
    let mut v: Value = serde_json::from_str(&fixture("hooks/pre_tool_use_write.json")).unwrap();
    v["cwd"] = json!(p(&env.repo));
    v["session_id"] = json!("orchestrator");
    for i in 0..2 {
        v["tool_input"]["file_path"] = json!(p(&wt(&r, i).join("api/new.rs")));
        let h = env.hook("pre-tool-use", &v);
        assert_eq!(h.code, 0, "{}", h.stdout);
    }
    assert_eq!(events(&env.journal("H-0001"), "session_bound").len(), 1);
    assert!(events(&env.journal("H-0002"), "session_bound").is_empty());
    assert!(events(&env.journal("H-0003"), "session_bound").is_empty());

    // The parent's session context lists its parts and the flow.
    let mut s: Value = serde_json::from_str(&fixture("hooks/session_start.json")).unwrap();
    s["cwd"] = json!(p(Path::new(r.json["worktree"].as_str().unwrap())));
    s["session_id"] = json!("orchestrator");
    let h = env.hook("session-start", &s);
    let ctx = h.json["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        ctx.contains("H-0002 API client retries (development"),
        "{ctx}"
    );
    assert!(ctx.contains("one subagent per open part"), "{ctx}");
    // And the Product Manager's criteria, with the `--tested` that answers
    // them (ADR 0068).
    for want in [
        "Acceptance criteria",
        "- a failed API call is retried with backoff",
        "- the web app shows a status banner",
        "propose-ready",
        "--tested",
        "`--tested` is required here",
    ] {
        assert!(ctx.contains(want), "{want} missing: {ctx}");
    }

    // A session started inside a part works on that part.
    s["cwd"] = json!(p(&wt(&r, 1)));
    s["session_id"] = json!("part");
    let h = env.hook("session-start", &s);
    let ctx = h.json["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(ctx.contains("H-0003 is a parallel part of H-0001"), "{ctx}");

    // An item without criteria gets no criteria block.
    let (_, plain_wt) = env.new_item("Plain");
    s["cwd"] = json!(p(&plain_wt));
    s["session_id"] = json!("plain");
    let h = env.hook("session-start", &s);
    let ctx = h.json["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(!ctx.contains("Acceptance criteria"), "{ctx}");
}

/// A fake `gh` that answers `pr view` and `api` (Unix only: a shell script).
#[cfg(unix)]
fn fake_gh(env: &Env) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let pr = json!({
        "number": 12, "url": "https://github.com/acme/app/pull/12",
        "title": "Retry webhooks", "body": "Adds retries.",
        "reviews": [{"author": {"login": "alice"}, "state": "CHANGES_REQUESTED",
                     "body": "Backoff needs a cap."}],
        "comments": [{"author": {"login": "carol"}, "body": "Log the attempt number."}]
    });
    let lines = json!([{"user": {"login": "alice"}, "path": "src/retry.rs", "line": 14,
                        "body": "Use saturating_mul here."}]);
    let dir = env.root.join("bin");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("pr.json"), pr.to_string()).unwrap();
    std::fs::write(dir.join("lines.json"), lines.to_string()).unwrap();
    let gh = dir.join("gh");
    let d = p(&dir);
    std::fs::write(
        &gh,
        format!(
            "#!/bin/sh\ncase \"$1\" in\n  pr) cat '{d}/pr.json' ;;\n  api) cat '{d}/lines.json' ;;\n  *) exit 1 ;;\nesac\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    gh
}

#[cfg(unix)]
#[test]
fn a_follow_up_item_starts_from_pr_feedback() {
    let env = Env::initialized();
    let gh = fake_gh(&env);
    let script = env.script(split_plan());
    let out = env
        .cmd(&env.repo)
        .env("HALL_GH", &gh)
        .env("HALL_RUNNER", format!("fake:{}", script.display()))
        .args(["new", "--follow-up", "https://github.com/acme/app/pull/12"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    let j: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(j["title"], "Follow-up: Retry webhooks");
    assert_eq!(j["follow_up"], "https://github.com/acme/app/pull/12");
    assert!(j.get("plan").is_none(), "follow-ups are not split");
    assert!(env.fake_calls().is_empty());
    let created = &env.journal("H-0001")[0];
    assert_eq!(created["follow_up"], "https://github.com/acme/app/pull/12");
    let req = created["request"].as_str().unwrap();
    assert!(
        req.contains("- @alice (changes requested): Backoff needs a cap."),
        "{req}"
    );
    assert!(
        req.contains("- @alice on src/retry.rs:14: Use saturating_mul here."),
        "{req}"
    );
    assert!(req.contains("- @carol: Log the attempt number."), "{req}");
}

#[test]
fn retry_releases_a_held_item() {
    let env = Env::initialized();
    let (id, wt) = env.new_item("Held work");
    // Not held, not escalated: nothing to retry.
    let r = env.hall(&env.repo, &["retry", &id, "--reason", "again"]);
    assert_eq!(r.code, 4, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "WRONG_STATE");

    commit_file(&wt, "a.rs", "fn a() {}\n");
    assert_eq!(env.hall(&wt, &["ready"]).code, 0);
    let journal = env
        .repo
        .join(".git/hallmark/items")
        .join(&id)
        .join("events.jsonl");
    for kind in ["budget", "run_failed", "ship_failed", "other"] {
        // Holds come from the loop; append one as the runner would.
        let held = json!({"v": 1, "t": "2026-10-09T12:00:00Z", "actor": "assayer",
                          "item": id, "event": "held", "kind": kind, "reason": "stopped"});
        let mut text = std::fs::read_to_string(&journal).unwrap();
        text.push_str(&format!("{held}\n"));
        std::fs::write(&journal, text).unwrap();

        let r = env.hall(&env.repo, &["retry", &id, "--reason", "budget raised"]);
        assert_eq!(r.code, 0, "{kind}: {}", r.stdout);
        assert_eq!(r.json["changed"], true, "{kind}");
        assert_eq!(r.json["state"], "checks", "the item keeps its place");
        let events = env.journal(&id);
        let last = events.last().unwrap();
        assert_eq!(last["event"], "released", "{kind}");
        assert_eq!(last["reason"], "budget raised");
    }
    // Released already: nothing left to retry.
    let r = env.hall(&env.repo, &["retry", &id, "--reason", "again"]);
    assert_eq!(r.code, 4, "{}", r.stdout);
}

#[test]
fn an_extension_for_the_planner_reaches_the_front_desk() {
    let env = Env::initialized();
    let r = env.hall(
        &env.repo,
        &["extensions", "enable", "mattpocock", "--role", "planner"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let script = env.script(json!([{"role": "intake", "structured": {
        "parallel": false, "reason": "One change.", "parts": []
    }}]));
    let r = env.hall_fake(&env.repo, &script, &["new", REQUEST]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let calls = env.fake_calls();
    let lead = calls.iter().find(|c| c["role"] == "intake").unwrap();
    let prompt = lead["prompt"].as_str().unwrap();
    let at = prompt
        .find("## Extensions\n")
        .unwrap_or_else(|| panic!("{prompt}"));
    assert!(prompt.find(REQUEST).unwrap() < at, "after the request");
    assert!(prompt[at..].contains("for the Front Desk"));
    assert!(prompt[at..].contains("<skill extension=\"mattpocock\" name=\"to-tickets\">"));
    assert!(
        prompt[at..].contains("any edge"),
        "how it fits a plan of parts"
    );
}

/// H-0001, open in development, with a 3-line change to `hooks.rs`.
fn open_item(env: &Env) -> PathBuf {
    let r = env.hall(
        &env.repo,
        &["new", "Retry failed webhook deliveries", "--no-split"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let wt = PathBuf::from(r.json["worktree"].as_str().unwrap());
    commit_file(
        &wt,
        "hooks.rs",
        "fn retry() {}\nfn cap() {}\nfn wait() {}\n",
    );
    wt
}

#[test]
fn the_lead_folds_a_request_into_an_open_item() {
    let env = Env::initialized();
    open_item(&env);
    let script = env.script(json!([
        story(),
        lead("merge", "H-0001", 40, &["hooks.rs"], "The same retry code.")
    ]));
    let r = env.hall_fake(&env.repo, &script, &["new", "Cap webhook retries at 6"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    // No new item: the reply is the open one, with the scope added.
    assert_eq!(r.json["id"], "H-0001");
    assert_eq!(r.json["created"], false);
    assert_eq!(r.json["plan"]["decision"], "merge");
    assert_eq!(r.json["plan"]["target"], "H-0001");
    assert_eq!(r.json["plan"]["reason"], "The same retry code.");
    assert!(!env.repo.join(".git/hallmark/items/H-0002").exists());
    let next: Vec<&str> = r.json["next"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(next[0].starts_with("cd "), "{next:?}");
    // The scope is on H-0001 for good: no "build it on its own instead".
    assert!(!next.iter().any(|n| n.contains("--no-merge")), "{next:?}");
    let j = env.journal("H-0001");
    let added = events(&j, "scope_added");
    assert_eq!(added.len(), 1);
    assert_eq!(added[0]["request"], "Cap webhook retries at 6");
    assert_eq!(
        added[0]["criteria"][0],
        "a failed API call is retried with backoff"
    );
    assert_eq!(added[0]["reason"], "The same retry code.");
    // State doesn't change.
    let st = env.hall(&env.repo, &["status", "H-0001"]);
    assert_eq!(st.json["state"], "development");
    let log = env.hall(&env.repo, &["log", "H-0001", "--kind", "all"]);
    assert!(log.stdout.contains("scope_added"), "{}", log.stdout);
    // The Lead was shown the board: the item, its request and its change,
    // on the full model.
    let calls = env.fake_calls();
    let lead_call = calls.iter().find(|c| c["role"] == "intake").unwrap();
    let prompt = lead_call["prompt"].as_str().unwrap();
    assert!(
        prompt.contains("- H-0001 [development] \"Retry failed webhook deliveries\""),
        "{prompt}"
    );
    assert!(
        prompt.contains("changed: 3 lines in 1 files: hooks.rs (3)"),
        "{prompt}"
    );
    assert_eq!(lead_call["model"], "sonnet");
    assert_eq!(calls[0]["model"], "sonnet");
    // The runs are kept with the item that took the request.
    let runs = env.repo.join(".git/hallmark/items/H-0001/runs");
    assert_eq!(std::fs::read_dir(&runs).unwrap().count(), 2);
}

#[test]
fn a_merge_past_the_size_limit_is_a_new_item() {
    let env = Env::initialized();
    open_item(&env);
    let script = env.script(json!([
        story(),
        lead(
            "merge",
            "H-0001",
            398,
            &["hooks.rs"],
            "The same retry code."
        )
    ]));
    let r = env.hall_fake(&env.repo, &script, &["new", "Rewrite webhook retries"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["id"], "H-0002");
    assert_eq!(r.json["created"], true);
    assert_eq!(r.json["plan"]["decision"], "new");
    let reason = r.json["plan"]["reason"].as_str().unwrap();
    assert!(reason.contains("intake.max_item_lines (400)"), "{reason}");
    assert!(events(&env.journal("H-0001"), "scope_added").is_empty());
}

#[test]
fn a_follow_up_says_what_it_builds_on() {
    let env = Env::initialized();
    open_item(&env);
    let script = env.script(json!([
        story(),
        lead(
            "follow_up",
            "H-0001",
            80,
            &["web/"],
            "Needs the retry code first."
        )
    ]));
    let r = env.hall_fake(
        &env.repo,
        &script,
        &["new", "Show retry counts in the web app"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["id"], "H-0002");
    assert_eq!(r.json["plan"]["decision"], "follow_up");
    assert_eq!(r.json["plan"]["target"], "H-0001");
    let j = env.journal("H-0002");
    let request = j[0]["request"].as_str().unwrap();
    assert!(
        request.starts_with(
            "Follows H-0001 (\"Retry failed webhook deliveries\", development): this builds on its change, which is not on this branch yet."
        ),
        "{request}"
    );
    assert!(
        request.ends_with("Show retry counts in the web app"),
        "{request}"
    );
    // The Product Manager's title names the item.
    assert_eq!(r.json["title"], REQUEST);
    let planned = events(&j, "planned");
    assert_eq!(planned[0]["decision"], "follow_up");
    assert_eq!(planned[0]["target"], "H-0001");
}

#[test]
fn a_duplicate_creates_nothing() {
    let env = Env::initialized();
    open_item(&env);
    let script = env.script(json!([
        story(),
        lead(
            "duplicate",
            "H-0001",
            0,
            &[],
            "H-0001 already retries failed deliveries."
        )
    ]));
    let r = env.hall_fake(&env.repo, &script, &["new", "Retry webhooks that fail"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["id"], "H-0001");
    assert_eq!(r.json["created"], false);
    assert_eq!(r.json["plan"]["decision"], "duplicate");
    assert!(!env.repo.join(".git/hallmark/items/H-0002").exists());
    assert!(events(&env.journal("H-0001"), "scope_added").is_empty());
}

#[test]
fn no_merge_always_makes_a_new_item() {
    let env = Env::initialized();
    open_item(&env);
    // The Lead is told to answer new, and a merge is refused if it doesn't.
    let script = env.script(json!([
        story(),
        lead("merge", "H-0001", 10, &["hooks.rs"], "Same code.")
    ]));
    let r = env.hall_fake(
        &env.repo,
        &script,
        &["new", "Cap webhook retries at 6", "--no-merge"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["id"], "H-0002");
    assert_eq!(r.json["plan"]["decision"], "new");
    assert!(events(&env.journal("H-0001"), "scope_added").is_empty());
    let calls = env.fake_calls();
    let prompt = calls.iter().find(|c| c["role"] == "intake").unwrap()["prompt"]
        .as_str()
        .unwrap();
    assert!(prompt.contains("answer decision \"new\""), "{prompt}");
    assert!(!prompt.contains("<board>"), "{prompt}");
    // An item is open, so it is not the fast path, and the Product Manager
    // is not told that nothing is open.
    assert_eq!(calls[0]["model"], "sonnet");
    let pm = calls[0]["prompt"].as_str().unwrap();
    assert!(!pm.contains("No open items."), "{pm}");
}

#[test]
fn propose_ready_wants_each_criterion_accounted_for_in_tested() {
    let env = Env::initialized();
    let script = env.script(json!([
        story(),
        lead("new", "", 20, &["hooks.rs"], "Nothing is open.")
    ]));
    let r = env.hall_fake(&env.repo, &script, &["new", "Retry failed webhooks"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let wt = PathBuf::from(r.json["worktree"].as_str().unwrap());
    // The reply to `hall new` already asks for `--tested`.
    let next = r.json["next"].to_string();
    assert!(
        next.contains("propose-ready") && next.contains("--tested"),
        "{next}"
    );
    let bare = env.hall(&wt, &["propose-ready", "--ask", "--summary", "done"]);
    assert_ne!(bare.code, 0, "{}", bare.stdout);
    let msg = bare.json["error"]["message"].as_str().unwrap();
    assert!(
        msg.contains("a failed API call is retried with backoff"),
        "{msg}"
    );
    let ok = env.hall(
        &wt,
        &[
            "propose-ready",
            "--ask",
            "--summary",
            "done",
            "--tested",
            "each criterion tried by hand",
        ],
    );
    assert_eq!(ok.code, 0, "{}", ok.stdout);
}

#[test]
fn the_last_merge_into_a_parent_asks_for_tested() {
    let env = Env::initialized();
    let r = split(&env);
    commit_file(&wt(&r, 0), "api/retry.rs", "fn retry() {}\n");
    commit_file(&wt(&r, 1), "web/banner.ts", "export {}\n");
    let first = env.hall(&env.repo, &["merge", "H-0002"]);
    assert_eq!(first.code, 0, "{}", first.stdout);
    let last = env.hall(&env.repo, &["merge", "H-0003"]);
    assert_eq!(last.code, 0, "{}", last.stdout);
    let next = last.json["next"].to_string();
    assert!(
        next.contains("propose-ready") && next.contains("--tested"),
        "{next}"
    );
}

#[test]
fn a_branch_asks_for_a_new_item_and_is_never_merged() {
    let env = Env::initialized();
    open_item(&env);
    let script = env.script(json!([
        story(),
        lead("merge", "H-0001", 10, &["hooks.rs"], "Same code.")
    ]));
    let r = env.hall_fake(
        &env.repo,
        &script,
        &["new", "Cap webhook retries at 6", "--branch", "feat/cap"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["created"], true, "{}", r.stdout);
    assert_eq!(r.json["branch"], "feat/cap");
    assert!(events(&env.journal("H-0001"), "scope_added").is_empty());
}

#[test]
fn a_title_asks_for_a_new_item_and_is_never_merged() {
    let env = Env::initialized();
    open_item(&env);
    let script = env.script(json!([
        story(),
        lead("merge", "H-0001", 10, &["hooks.rs"], "Same code.")
    ]));
    let r = env.hall_fake(
        &env.repo,
        &script,
        &["new", "Cap webhook retries at 6", "--title", "Cap retries"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["id"], "H-0002");
    assert_eq!(r.json["created"], true);
    assert!(events(&env.journal("H-0001"), "scope_added").is_empty());
}

#[test]
fn a_merge_into_a_parent_counts_its_open_parts_lines() {
    let env = Env::initialized();
    let r = split(&env);
    // An open part of H-0001 has 395 changed lines; the parent's own branch
    // has none until the parts merge.
    let body: String = (0..395).map(|i| format!("fn f{i}() {{}}\n")).collect();
    commit_file(&wt(&r, 0), "api/big.rs", &body);
    let script = env.script(json!([
        story(),
        lead("merge", "H-0001", 20, &["api/"], "The same retry code.")
    ]));
    let r = env.hall_fake(&env.repo, &script, &["new", "Cap webhook retries at 6"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["created"], true, "{}", r.stdout);
    assert_eq!(r.json["plan"]["decision"], "new");
    let reason = r.json["plan"]["reason"].as_str().unwrap();
    assert!(reason.contains("intake.max_item_lines (400)"), "{reason}");
    assert!(events(&env.journal("H-0001"), "scope_added").is_empty());
}

#[cfg(unix)]
#[test]
fn an_issue_asks_for_a_new_item_and_is_never_merged() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::initialized();
    open_item(&env);
    let fake = env.root.join("gh");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho '{\"number\":212,\"title\":\"Cap webhook retries\",\"body\":\"At 6 attempts.\",\"url\":\"https://github.com/o/r/issues/212\"}'\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let script = env.script(json!([
        story(),
        lead("merge", "H-0001", 10, &["hooks.rs"], "Same code.")
    ]));
    let out = env
        .cmd(&env.repo)
        .env("HALL_GH", &fake)
        .env("HALL_RUNNER", format!("fake:{}", script.display()))
        .args(["new", "--issue", "212"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    let j: Value = serde_json::from_str(stdout.trim()).unwrap();
    // A new item that carries the issue, so its PR closes it.
    assert_eq!(j["id"], "H-0002", "{stdout}");
    assert_eq!(j["created"], true);
    assert_eq!(j["issue"]["number"], 212);
    assert!(events(&env.journal("H-0001"), "scope_added").is_empty());
}

#[test]
fn a_target_that_left_development_during_planning_takes_no_scope() {
    let env = Env::initialized();
    // Planning can take minutes: the target is sent to review after the
    // Lead decided. The scope is checked again under the repo lock.
    let wt = open_item(&env);
    let j = env.repo.join(".git/hallmark/items/H-0001/events.jsonl");
    let before = std::fs::read_to_string(&j).unwrap();
    let ready = json!({
        "v": 1, "t": jiff::Timestamp::now().display_with_offset(jiff::tz::Offset::UTC).to_string(), "actor": "you", "item": "H-0001",
        "event": "ready", "sha": "abc1234", "round": 1
    });
    std::fs::write(&j, format!("{before}{ready}\n")).unwrap();
    let repo = hallmark::repo::Repo::discover(&wt).unwrap();
    let plan = hallmark::intake::Plan::single(true, "merge H-0001");
    let target = "H-0001".parse().unwrap();
    let added = hallmark::commands::new::add_scope(
        &repo,
        target,
        &plan,
        &[],
        "Cap webhook retries at 6",
        0.0,
    );
    assert!(added.unwrap().is_none(), "the frozen item took the scope");
    assert!(events(&env.journal("H-0001"), "scope_added").is_empty());
}

#[test]
fn a_rate_limited_product_manager_stops_the_planning() {
    let env = Env::initialized();
    let script = env.script(json!([{"role": "pm", "fail": "rate_limit"}]));
    let r = env.hall_fake(&env.repo, &script, &["new", REQUEST]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["id"], "H-0001");
    let reason = r.json["plan"]["reason"].as_str().unwrap();
    assert!(
        reason.starts_with("the Product Manager's run failed"),
        "{reason}"
    );
    // The Lead would hit the same limit: it never ran.
    assert_eq!(env.fake_calls().len(), 1);
}

//! `hall plan` (ADR 0068): a list of requests planned together, recorded and
//! shown. Every model run is the fake runner.

use std::path::{Path, PathBuf};

use crate::common::{Env, Reply, commit_file, git};
use insta::assert_json_snapshot;
use serde_json::{Value, json};

fn story(title: &str, criteria: &[&str]) -> Value {
    json!({
        "title": title, "criteria": criteria, "priority": "next",
        "duplicate_of": "", "reason": "normal work"
    })
}

fn pm(stories: &[Value]) -> Value {
    json!({"role": "pm", "structured": {"stories": stories}})
}

fn lead(decisions: Value) -> Value {
    json!({"role": "intake", "structured": {"decisions": decisions}})
}

fn step(stories: &[u32], decision: &str, target: &str, after: &[&str]) -> Value {
    json!({
        "stories": stories, "decision": decision, "target": target, "after": after,
        "paths": ["src/retry.rs"], "estimate_lines": 40, "approach": "Reuse the queue", "reason": "it fits"
    })
}

fn three() -> Value {
    json!([
        pm(&[
            story("Retry webhooks", &["A failed delivery is retried"]),
            story("Show retries", &["The page lists the retries"]),
            story("Cap retries", &["A retry stops after 6 attempts"]),
        ]),
        lead(json!([
            step(&[1, 3], "new", "", &[]),
            step(&[2], "new", "", &["D1"]),
        ])),
    ])
}

const THREE: [&str; 4] = ["plan", "Retry webhooks", "Show the retries", "Stop at 6"];

fn made(env: &Env) -> Reply {
    let r = env.hall_fake(&env.repo, &env.script(three()), &THREE);
    assert_eq!(r.code, 0, "{}", r.stdout);
    r
}

fn nothing_created(env: &Env) {
    let s = env.hall(&env.repo, &["status", "--all"]);
    assert_eq!(s.json["items"], json!([]));
}

#[test]
fn a_list_becomes_one_recorded_plan_and_no_items() {
    let env = Env::initialized();
    let r = made(&env);
    assert_json_snapshot!("plan_made", r.json, { ".plan.created_at" => "[time]" });
    nothing_created(&env);

    // One run each: the Product Manager over every request, then the Lead
    // over every story.
    let calls = env.fake_calls();
    let roles: Vec<&str> = calls.iter().map(|c| c["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["pm", "intake"]);
    // A list runs on the full model, even with nothing open.
    assert!(calls.iter().all(|c| c["model"] == "sonnet"), "{calls:?}");
    let prompt = |i: usize| calls[i]["prompt"].as_str().unwrap();
    for want in ["<request n=\"3\">\nStop at 6", "You plan for the project"] {
        assert!(prompt(0).contains(want), "{}", prompt(0));
    }
    for want in [
        "<story n=\"2\">\nrequest: Show the retries\ntitle: Show retries",
        "criterion: A retry stops after 6 attempts",
        "You plan for the project",
        "under 400 lines",
    ] {
        assert!(prompt(1).contains(want), "{}", prompt(1));
    }

    // The journal has both events, and the runs are kept beside it.
    let dir = env.repo.join(".git/hallmark/plans/P-0001");
    let text = std::fs::read_to_string(dir.join("events.jsonl")).unwrap();
    let kinds: Vec<String> = text
        .lines()
        .map(|l| {
            let v: Value = serde_json::from_str(l).unwrap();
            v["event"].as_str().unwrap().to_string()
        })
        .collect();
    assert_eq!(kinds, ["stories", "planned"]);
    assert_eq!(std::fs::read_dir(dir.join("runs")).unwrap().count(), 2);
}

#[test]
fn a_plan_is_shown_again_and_listed() {
    let env = Env::initialized();
    let none = env.hall(&env.repo, &["plan", "--open"]);
    assert_eq!(none.json["plans"], json!([]));
    let first = made(&env);
    let second = env.hall_fake(
        &env.repo,
        &env.script(json!([
            pm(&[story("Export", &["CSV"])]),
            lead(json!([step(&[1], "new", "", &[])])),
        ])),
        &["plan", "Export orders"],
    );
    assert_eq!(second.json["plan"]["id"], "P-0002", "{}", second.stdout);

    let shown = env.hall(&env.repo, &["plan", "P-1"]);
    assert_eq!(shown.code, 0, "{}", shown.stdout);
    assert_eq!(shown.json["created"], false);
    assert_eq!(shown.json["plan"], first.json["plan"]);

    let open = env.hall(&env.repo, &["plan", "--open"]);
    let ids: Vec<&str> = open.json["plans"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["P-0001", "P-0002"]);
    assert_json_snapshot!("plans_open", open.json, { ".plans[].created_at" => "[time]" });

    let r = env.hall(&env.repo, &["plan", "P-9"]);
    assert_eq!(r.code, 3, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "PLAN_NOT_FOUND");
}

#[test]
fn a_file_has_one_request_per_paragraph() {
    let env = Env::initialized();
    let f = env.root.join("list.md");
    std::fs::write(
        &f,
        "Retry webhooks\nwith backoff\n\nShow the retries\n\n\nStop at 6\n",
    )
    .unwrap();
    let r = env.hall_fake(
        &env.repo,
        &env.script(three()),
        &["plan", "--file", f.to_str().unwrap()],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let requests: Vec<&str> = r.json["plan"]["stories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["request"].as_str().unwrap())
        .collect();
    assert_eq!(
        requests,
        [
            "Retry webhooks\nwith backoff",
            "Show the retries",
            "Stop at 6"
        ]
    );
}

#[test]
fn a_file_of_dash_is_stdin() {
    let env = Env::initialized();
    let script = env.script(json!([
        pm(&[story("One", &["a"]), story("Two", &["b"])]),
        lead(json!([])),
    ]));
    let out = env
        .cmd(&env.repo)
        .args(["plan", "--file", "-"])
        .env("HALL_RUNNER", format!("fake:{}", script.display()))
        .write_stdin("Retry webhooks\n\nShow the retries\n")
        .output()
        .unwrap();
    let r = crate::common::reply(out);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let s = &r.json["plan"]["stories"];
    assert_eq!(s[0]["request"], "Retry webhooks", "{}", r.stdout);
    assert_eq!(s[1]["request"], "Show the retries");
}

#[test]
fn a_list_is_planned_against_the_open_items() {
    let env = Env::initialized();
    let r = env.hall(&env.repo, &["new", "Retry deliveries", "--no-split"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let wt = std::path::PathBuf::from(r.json["worktree"].as_str().unwrap());
    crate::common::commit_file(&wt, "hooks.rs", "fn retry() {}\n");
    let before = env.journal("H-0001");
    let r = env.hall_fake(
        &env.repo,
        &env.script(json!([
            pm(&[story("Cap", &["a"]), story("Show", &["b"])]),
            lead(json!([
                step(&[1], "merge", "H-0001", &[]),
                step(&[2], "follow_up", "H-0001", &[]),
            ])),
        ])),
        &["plan", "Cap retries", "Show retries"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let d = &r.json["plan"]["decisions"];
    for (i, kind) in ["merge", "follow_up"].into_iter().enumerate() {
        assert_eq!(d[i]["decision"], kind, "{}", r.stdout);
        assert_eq!(d[i]["target"], "H-0001");
    }
    let calls = env.fake_calls();
    assert_eq!(calls.len(), 2);
    for c in &calls {
        let prompt = c["prompt"].as_str().unwrap();
        assert!(prompt.contains("- H-0001 [development]"), "{prompt}");
        assert_eq!(c["model"], "sonnet");
    }
    assert_eq!(env.journal("H-0001"), before);
}

#[test]
fn a_planner_extension_reaches_the_lead() {
    let env = Env::initialized();
    let r = env.hall(
        &env.repo,
        &["extensions", "enable", "mattpocock", "--role", "planner"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    made(&env);
    let calls = env.fake_calls();
    let prompt = calls[1]["prompt"].as_str().unwrap();
    assert!(prompt.contains("## Extensions\n"), "{prompt}");
}

#[test]
fn a_plan_takes_thirty_requests() {
    let env = Env::initialized();
    let many: Vec<String> = (0..30).map(|i| format!("Request {i}")).collect();
    let mut args = vec!["plan"];
    args.extend(many.iter().map(String::as_str));
    let stories: Vec<Value> = many.iter().map(|t| story(t, &["a"])).collect();
    let script = env.script(json!([pm(&stories), lead(json!([]))]));
    let r = env.hall_fake(&env.repo, &script, &args);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["plan"]["stories"].as_array().unwrap().len(), 30);
}

#[test]
fn a_limit_or_a_cap_says_how_to_go_on() {
    for role in ["pm", "intake"] {
        for (fail, want) in [
            ("rate_limit", "run `hall plan` again after the reset"),
            ("budget", "hall budget --set intake.max_usd="),
            ("timeout", "hall budget --set intake.timeout="),
        ] {
            let env = Env::initialized();
            let failing = json!({"role": role, "fail": fail});
            let script = if role == "pm" {
                json!([failing])
            } else {
                json!([pm(&[story("One", &["a"])]), failing])
            };
            let r = env.hall_fake(&env.repo, &env.script(script), &["plan", "One"]);
            let e = &r.json["error"];
            assert_eq!(e["code"], "RUN_FAILED", "{}", r.stdout);
            assert!(!r.stdout.contains("hall drop"), "{}", r.stdout);
            assert!(e.to_string().contains(want), "{role} {}", r.stdout);
            let paused = env.repo_journal().iter().any(|ev| ev["event"] == "paused");
            assert_eq!(paused, fail == "rate_limit", "{role} {fail}");
        }
    }
}

#[test]
fn a_decision_that_breaks_a_rule_is_replaced_and_the_reply_says_why() {
    let env = Env::initialized();
    let r = env.hall_fake(
        &env.repo,
        &env.script(json!([
            pm(&[story("One", &["a"]), story("Two", &["b"])]),
            lead(json!([step(&[1, 2], "merge", "H-0042", &[])])),
        ])),
        &["plan", "One", "Two"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let d = r.json["plan"]["decisions"].as_array().unwrap();
    assert_eq!(d.len(), 2, "{}", r.stdout);
    assert!(d.iter().all(|d| d["decision"] == "new"));
    let changed = r.json["plan"]["changed"][0].as_str().unwrap();
    assert!(changed.contains("H-0042 is not open"), "{changed}");
}

#[test]
fn a_run_that_fails_or_is_blocked_records_nothing() {
    let env = Env::initialized();
    let ok = pm(&[story("One", &["a"])]);
    for (script, code, exit) in [
        // The Product Manager fails, then the Lead, then a story is missing.
        (json!([{"role": "pm", "fail": "timeout"}]), "RUN_FAILED", 1),
        (
            json!([ok, {"role": "intake", "fail": "timeout"}]),
            "RUN_FAILED",
            1,
        ),
        (json!([pm(&[])]), "RUN_FAILED", 1),
    ] {
        let r = env.hall_fake(&env.repo, &env.script(script), &["plan", "One"]);
        assert_eq!(r.code, exit, "{}", r.stdout);
        assert_eq!(r.json["error"]["code"], code);
        assert!(!r.json["error"]["next"].as_array().unwrap().is_empty());
    }
    // A cap that is already used up stops it before any run.
    let set = env.hall(&env.repo, &["budget", "--set", "intake.daily=1"]);
    assert_eq!(set.code, 0, "{}", set.stdout);
    let before = env.fake_calls().len();
    let r = env.hall_fake(&env.repo, &env.script(three()), &THREE);
    assert_eq!(r.code, 4, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "BUDGET_EXCEEDED");
    assert!(env.fake_calls().len() <= before);

    assert_eq!(
        env.hall(&env.repo, &["plan", "--open"]).json["plans"],
        json!([])
    );
    nothing_created(&env);
}

#[test]
fn a_plan_needs_requests_and_only_one_source() {
    let env = Env::initialized();
    let many: Vec<String> = (0..31).map(|i| format!("Request {i}")).collect();
    let mut long = vec!["plan"];
    long.extend(many.iter().map(String::as_str));
    for args in [
        &["plan"][..],
        &["plan", "  "],
        &["plan", "--file", "nope.md"],
        &["plan", "One", "--open"],
        &["plan", "One", "--file", "x"],
        &long,
    ] {
        let r = env.hall(&env.repo, args);
        assert_eq!(r.code, 2, "{args:?}: {}", r.stdout);
        assert_eq!(r.json["error"]["code"], "USAGE");
    }
    // A plan's ID among several words isn't planned as a request.
    let r = env.hall_fake(&env.repo, &env.script(three()), &["plan", "P-1", "P-2"]);
    assert_eq!(r.code, 2, "{}", r.stdout);
    assert_eq!(r.json["error"]["next"], json!(["hall plan P-0001"]));
    assert!(env.fake_calls().is_empty());
}

/// Plans three requests and returns where both planners ran.
fn planned_in(env: &Env) -> (PathBuf, Reply) {
    let seen = env.fake_calls().len();
    let r = made(env);
    let calls = env.fake_calls();
    let dirs: Vec<&str> = calls[seen..]
        .iter()
        .map(|c| c["cwd"].as_str().unwrap())
        .collect();
    assert_eq!(dirs.len(), 2);
    assert_eq!(dirs[0], dirs[1]);
    (PathBuf::from(dirs[0]), r)
}

fn head(dir: &Path) -> String {
    git(dir, &["rev-parse", "HEAD"])
}

#[test]
fn planners_read_the_base_whatever_the_main_checkout_holds() {
    let env = Env::initialized();
    git(&env.repo, &["branch", "old"]);
    commit_file(&env.repo, "landed.rs", "// on the base\n");
    let base = head(&env.repo);
    git(&env.repo, &["checkout", "-q", "old"]);
    std::fs::write(env.repo.join("README.md"), "mine\n").unwrap();
    std::fs::write(env.repo.join("draft.rs"), "mine\n").unwrap();
    let status = git(&env.repo, &["status", "--porcelain", "--branch"]);

    let (dir, r) = planned_in(&env);
    assert_eq!(dir, env.root.join("app-assay-base"));
    assert_eq!(head(&dir), base);
    assert!(dir.join("landed.rs").exists() && !dir.join("draft.rs").exists());
    let calls = env.fake_calls();
    let map = calls[1]["prompt"].as_str().unwrap();
    assert!(map.contains("landed.rs"), "{map}");
    assert!(!map.contains("draft.rs"), "{map}");
    assert!(r.json["plan"]["changed"].is_null(), "{}", r.stdout);

    // Your checkout is as you left it.
    assert_eq!(
        git(&env.repo, &["status", "--porcelain", "--branch"]),
        status
    );
    assert_eq!(
        std::fs::read_to_string(env.repo.join("README.md")).unwrap(),
        "mine\n"
    );

    // An unchanged base moves nothing: the reflog has one line per checkout.
    let moves = || git(&dir, &["reflog", "--format=%H"]).lines().count();
    let before = moves();
    assert_eq!(planned_in(&env).0, dir);
    assert_eq!(moves(), before);

    // A base that moved moves it.
    let work = env.root.join("work");
    let w = work.to_str().unwrap();
    git(&env.repo, &["worktree", "add", "-q", w, "main"]);
    let moved = commit_file(&work, "later.rs", "// later\n");
    assert_eq!(planned_in(&env).0, dir);
    assert_eq!(head(&dir), moved);
    assert_eq!(moves(), before + 1);
}

#[test]
fn a_main_checkout_that_is_the_base_needs_no_copy() {
    let env = Env::initialized();
    assert_eq!(planned_in(&env).0, env.repo);
    assert!(!env.root.join("app-assay-base").exists());
}

#[test]
fn planning_says_when_it_could_not_read_the_base() {
    let env = Env::initialized();
    std::fs::write(env.repo.join("README.md"), "mine\n").unwrap();
    let theirs = env.root.join("app-assay-base");
    std::fs::create_dir(&theirs).unwrap();
    std::fs::write(theirs.join("notes.txt"), "not hall's\n").unwrap();
    const SAID: &str = "planned from the main checkout as it is, not from main";

    let (dir, r) = planned_in(&env);
    assert_eq!(dir, env.repo);
    let changed = r.json["plan"]["changed"][0].as_str().unwrap();
    assert!(changed.contains(SAID), "{changed}");
    assert!(theirs.join("notes.txt").exists());

    let steps = json!([
        {"role": "pm", "structured": story("Retry webhooks", &["A delivery is retried"])},
        {"role": "intake", "structured": {
            "decision": "new", "target": "", "parallel": false, "parts": [],
            "paths": [], "estimate_lines": 10, "reason": "It is new."
        }},
    ]);
    let r = env.hall_fake(&env.repo, &env.script(steps), &["new", "Retry webhooks"]);
    let reason = r.json["plan"]["reason"].as_str().unwrap();
    assert!(
        reason.starts_with("It is new. (") && reason.contains(SAID),
        "{reason}"
    );
}

/// The repository map in the Lead's prompt of the last run.
fn last_map(env: &Env) -> String {
    let calls = env.fake_calls();
    calls.last().unwrap()["prompt"].as_str().unwrap().into()
}

#[test]
fn planners_read_origins_base_when_the_local_one_is_behind() {
    let env = Env::initialized();
    commit_file(&env.repo, "CLAUDE.md", "# Old rules\n");
    let local = head(&env.repo);
    let origin = env.root.join("origin.git");
    let o = origin.to_str().unwrap();
    git(&env.root, &["init", "-q", "--bare", "-b", "main", o]);
    git(&env.repo, &["remote", "add", "origin", o]);
    git(&env.repo, &["push", "-q", "origin", "main"]);
    let work = env.root.join("work");
    git(&env.root, &["clone", "-q", o, work.to_str().unwrap()]);
    commit_file(&work, "upstream.rs", "// upstream\n");
    let ahead = commit_file(&work, "CLAUDE.md", "# New rules\n");
    git(&work, &["push", "-q", "origin", "main"]);

    let (dir, _) = planned_in(&env);
    assert_eq!(dir, env.root.join("app-assay-base"));
    assert_eq!(head(&dir), ahead);
    let map = last_map(&env);
    assert!(map.contains("upstream.rs"), "{map}");
    assert!(
        map.contains("# New rules") && !map.contains("# Old rules"),
        "{map}"
    );
    assert_eq!(git(&env.repo, &["rev-parse", "main"]), local);
}

#[test]
fn a_new_item_is_planned_in_the_base_checkout() {
    let env = Env::initialized();
    git(&env.repo, &["branch", "old"]);
    commit_file(&env.repo, "landed.rs", "// on the base\n");
    git(&env.repo, &["checkout", "-q", "old"]);

    let steps = json!([
        {"role": "pm", "structured": story("Retry webhooks", &["A delivery is retried"])},
        {"role": "intake", "structured": {
            "decision": "new", "target": "", "parallel": false, "parts": [],
            "paths": [], "estimate_lines": 10, "reason": "It is new."
        }},
    ]);
    let r = env.hall_fake(&env.repo, &env.script(steps), &["new", "Retry webhooks"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let calls = env.fake_calls();
    let roles: Vec<&str> = calls.iter().map(|c| c["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["pm", "intake"]);
    for c in &calls {
        let cwd = PathBuf::from(c["cwd"].as_str().unwrap());
        assert_eq!(cwd, env.root.join("app-assay-base"));
    }
    assert!(last_map(&env).contains("landed.rs"));
}

#[test]
fn the_base_checkout_stays_put_while_a_run_reads_it() {
    let env = Env::initialized();
    git(&env.repo, &["checkout", "-q", "-b", "mine"]);
    let work = env.root.join("work");
    let w = work.to_str().unwrap();
    git(&env.repo, &["worktree", "add", "-q", w, "main"]);
    let started = commit_file(&work, "landed.rs", "// on the base\n");
    let inner = env.root.join("inner.json");

    // The first run's Product Manager moves the base and plans again.
    let mut steps = three();
    let mut again = steps.as_array().unwrap().clone();
    steps[0]["run"] = json!([
        format!("git -C \"{w}\" commit -q --allow-empty -m later"),
        format!("{{hall}} plan One Two Three > \"{}\"", inner.display()),
    ]);
    steps.as_array_mut().unwrap().append(&mut again);
    let r = env.hall_fake(&env.repo, &env.script(steps), &THREE);
    assert_eq!(r.code, 0, "{}", r.stdout);

    let dir = env.root.join("app-assay-base");
    assert_ne!(head(&work), started);
    assert_eq!(head(&dir), started);
    let calls = env.fake_calls();
    assert_eq!(calls.len(), 4);
    for c in &calls {
        assert_eq!(PathBuf::from(c["cwd"].as_str().unwrap()), dir);
    }
    let said: Value = serde_json::from_str(&std::fs::read_to_string(&inner).unwrap()).unwrap();
    let note = said["plan"]["changed"][0].as_str().unwrap();
    assert!(
        note.contains("another planning run was reading it"),
        "{note}"
    );
    assert!(r.json["plan"]["changed"].is_null(), "{}", r.stdout);

    // Once it is released, the next run moves it.
    planned_in(&env);
    assert_eq!(head(&dir), head(&work));
}

#[test]
fn planning_says_when_the_main_checkout_changed_under_it() {
    let env = Env::initialized();
    let mut steps = three();
    steps[0]["files"] = json!({"draft.rs": "mine\n"});
    let r = env.hall_fake(&env.repo, &env.script(steps), &THREE);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let note = r.json["plan"]["changed"][0].as_str().unwrap();
    assert!(note.contains("main checkout changed"), "{note}");
}

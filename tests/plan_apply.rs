//! `hall plan apply` (ADR 0068): a recorded plan becomes backlog items, once,
//! with no model run.

mod common;

use std::path::PathBuf;

use common::{Env, Reply, commit_file, git};
use insta::assert_json_snapshot;
use serde_json::{Value, json};

fn story(title: &str, priority: &str) -> Value {
    json!({
        "title": title, "criteria": [format!("{title} works")], "priority": priority,
        "duplicate_of": "", "reason": "normal work"
    })
}

fn step(stories: &[u32], decision: &str, target: &str, after: &[&str]) -> Value {
    json!({
        "stories": stories, "decision": decision, "target": target, "after": after,
        "paths": ["src/retry.rs"], "estimate_lines": 40, "approach": "Reuse the queue",
        "reason": "it fits"
    })
}

/// Records a plan of these stories, each requested as `<title>, please`.
fn plan(env: &Env, stories: &[(&str, &str)], steps: Value) {
    let list: Vec<Value> = stories.iter().map(|(t, p)| story(t, p)).collect();
    let script = env.script(json!([
        {"role": "pm", "structured": {"stories": list}},
        {"role": "intake", "structured": {"decisions": steps}},
    ]));
    let requests: Vec<String> = stories
        .iter()
        .map(|(t, _)| format!("{t}, please"))
        .collect();
    let mut args = vec!["plan"];
    args.extend(requests.iter().map(String::as_str));
    let r = env.hall_fake(&env.repo, &script, &args);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["plan"].get("changed"), None, "{}", r.stdout);
}

/// Applies the plan with a runner that has no step to give, so a model run
/// would fail; `fake_calls` then holds only the plan's two.
fn apply(env: &Env, id: &str) -> Reply {
    let calls = env.fake_calls().len();
    let r = env.hall_fake(&env.repo, &env.script(json!([])), &["plan", "apply", id]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(env.fake_calls().len(), calls, "a model ran");
    r
}

fn show(env: &Env, id: &str) -> Value {
    env.hall(&env.repo, &["status", id]).json
}

/// The IDs of every item there is.
fn ids(env: &Env) -> Vec<String> {
    let r = env.hall(&env.repo, &["status", "--all"]);
    let mut v: Vec<String> = r.json["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect();
    v.sort();
    v
}

/// Each decision's outcome and item.
fn done(r: &Reply) -> Vec<(u64, String, String)> {
    r.json["plan"]["applied"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            let s = |k: &str| a[k].as_str().unwrap().to_string();
            (a["decision"].as_u64().unwrap(), s("outcome"), s("item"))
        })
        .collect()
}

fn all(v: &[(u64, &str, &str)]) -> Vec<(u64, String, String)> {
    v.iter()
        .map(|(n, o, i)| (*n, o.to_string(), i.to_string()))
        .collect()
}

fn created(env: &Env, id: &str) -> Value {
    env.journal(id)[0].clone()
}

fn scopes(env: &Env, id: &str) -> Vec<Value> {
    env.journal(id)
        .into_iter()
        .filter(|e| e["event"] == "scope_added")
        .collect()
}

fn journal(env: &Env) -> PathBuf {
    env.repo.join(".git/hallmark/plans/P-0001/events.jsonl")
}

/// Forgets that these decisions were carried out, as when an apply stopped
/// after it wrote the item and before it said so.
fn forget(env: &Env, decisions: &[u64]) {
    let text = std::fs::read_to_string(journal(env)).unwrap();
    let kept: String = text
        .lines()
        .filter(|l| {
            let v: Value = serde_json::from_str(l).unwrap();
            !(v["event"] == "applied" && decisions.contains(&v["decision"].as_u64().unwrap()))
        })
        .map(|l| format!("{l}\n"))
        .collect();
    assert_ne!(kept, text);
    std::fs::write(journal(env), kept).unwrap();
}

#[test]
fn a_plan_becomes_backlog_items_in_its_order() {
    let env = Env::initialized();
    let before = git(&env.repo, &["branch", "--list"]);
    plan(
        &env,
        &[("Retry", "later"), ("Show", "next"), ("Cap", "now")],
        json!([
            step(&[1, 3], "new", "", &[]),
            step(&[2], "new", "", &["D1"])
        ]),
    );
    let r = apply(&env, "P-1");
    assert_eq!(r.json["changed"], true);
    assert_eq!(
        done(&r),
        all(&[(1, "created", "H-0001"), (2, "created", "H-0002")])
    );
    assert_eq!(ids(&env), ["H-0001", "H-0002"]);
    assert_eq!(git(&env.repo, &["branch", "--list"]), before);

    // The group keeps both stories, the most urgent priority, the advice.
    let a = show(&env, "H-0001");
    assert_eq!(a["state"], "backlog");
    assert_eq!(a["title"], "Retry; Cap");
    let c = created(&env, "H-0001");
    assert_eq!(c["criteria"], json!(["Retry works", "Cap works"]));
    assert_eq!(
        c["request"],
        "Retry:\nRetry, please\n\nCap:\nCap, please\n\n\
         The Lead's advice (not a requirement): Reuse the queue"
    );
    assert_eq!(
        c["backlog"],
        json!({"priority": "now", "estimate_lines": 40, "plan": {"plan": "P-0001", "decision": 1}})
    );
    let c = created(&env, "H-0002");
    assert_eq!(c["backlog"]["after"], json!(["H-0001"]));
    assert_eq!(c["backlog"]["priority"], "next");
    assert!(
        c["request"]
            .as_str()
            .unwrap()
            .starts_with("Show, please\n\n")
    );
}

#[test]
fn a_decision_can_wait_for_a_later_one() {
    let env = Env::initialized();
    plan(
        &env,
        &[("Show", "next"), ("Retry", "next")],
        json!([step(&[1], "new", "", &["D2"]), step(&[2], "new", "", &[])]),
    );
    apply(&env, "P-1");
    assert_eq!(show(&env, "H-0001")["title"], "Retry");
    assert_eq!(
        created(&env, "H-0002")["backlog"]["after"],
        json!(["H-0001"])
    );
}

#[test]
fn an_applied_plan_is_shown_and_never_applied_twice() {
    let env = Env::initialized();
    plan(
        &env,
        &[("Retry", "next")],
        json!([step(&[1], "new", "", &[])]),
    );
    let open = env.hall(&env.repo, &["plan", "--open"]);
    assert_eq!(open.json["plans"].as_array().unwrap().len(), 1);
    let first = apply(&env, "P-1");
    let again = apply(&env, "P-1");
    assert_eq!(again.json["changed"], false);
    assert_eq!(again.json["plan"], first.json["plan"]);
    assert_eq!(ids(&env), ["H-0001"]);

    let shown = env.hall(&env.repo, &["plan", "P-1"]);
    assert_eq!(shown.json["plan"]["state"], "applied");
    assert_eq!(shown.json["plan"]["applied"][0]["item"], "H-0001");
    assert_eq!(
        shown.json["next"],
        json!(["hall next --start", "hall status --open"])
    );
    let open = env.hall(&env.repo, &["plan", "--open"]);
    assert_eq!(open.json["plans"], json!([]));

    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    let text = hallmark::commands::apply::apply(&repo, "P-1").unwrap().text;
    let want = "P-0001 was already applied; nothing was created.\n\n\
                D1 created H-0001\n   Retry\n   it fits\n";
    assert!(text.starts_with(want), "{text}");
    // Shown, the plan says what became of each decision.
    let args = hallmark::cli::PlanArgs {
        action: None,
        requests: vec!["P-1".into()],
        file: None,
        open: false,
    };
    let text = hallmark::commands::plan::plan(&env.repo, args)
        .unwrap()
        .text;
    for want in ["in 1 decision · applied", "· created H-0001"] {
        assert!(text.contains(want), "{text}");
    }
}

#[test]
fn a_merge_adds_scope_and_a_duplicate_creates_nothing() {
    let env = Env::initialized();
    env.new_item("Webhooks");
    env.new_item("Export");
    plan(
        &env,
        &[
            ("Retry", "next"),
            ("CSV", "next"),
            ("Show", "next"),
            ("Log", "next"),
        ],
        json!([
            step(&[1], "merge", "H-0001", &["H-0002"]),
            step(&[2], "duplicate", "H-0002", &[]),
            step(&[3], "new", "", &["D1", "D2"]),
            step(&[4], "follow_up", "H-0001", &[]),
        ]),
    );
    let r = apply(&env, "P-1");
    assert_eq!(
        done(&r),
        all(&[
            (1, "merged", "H-0001"),
            (2, "duplicate", "H-0002"),
            (3, "created", "H-0003"),
            (4, "created", "H-0004"),
        ])
    );
    let s = &scopes(&env, "H-0001")[0];
    assert_eq!(s["criteria"], json!(["Retry works"]));
    // The target is started already, so its scope says what comes first.
    assert_eq!(
        s["request"],
        "Retry, please\n\nThe Lead's advice (not a requirement): Reuse the queue\n\n\
         This part needs H-0002 first."
    );
    assert_eq!(env.journal("H-0002").len(), 1, "the duplicate wrote to it");
    assert_eq!(
        created(&env, "H-0003")["backlog"]["after"],
        json!(["H-0001", "H-0002"])
    );
    let f = created(&env, "H-0004");
    assert_eq!(f["backlog"]["after"], json!(["H-0001"]));
    assert!(f["request"].as_str().unwrap().starts_with("Follows H-0001"));
}

#[test]
fn a_merge_its_target_cannot_take_any_more_is_one_new_item() {
    let env = Env::initialized();
    let (_, wt) = env.new_item("Webhooks");
    env.new_item("Export");
    plan(
        &env,
        &[("Retry", "next"), ("Cap", "next"), ("CSV", "next")],
        json!([
            step(&[1], "merge", "H-0001", &[]),
            step(&[2], "merge", "H-0001", &[]),
            step(&[3], "merge", "H-0002", &[]),
        ]),
    );
    // Since the plan, H-0001 grew to where only one more request fits, and
    // H-0002 was dropped.
    std::fs::write(wt.join("big.txt"), "x\n".repeat(330)).unwrap();
    git(&wt, &["add", "-A"]);
    git(&wt, &["commit", "-m", "feat: big"]);
    assert_eq!(
        env.hall(&env.repo, &["drop", "H-0002", "--reason", "no"])
            .code,
        0
    );

    let r = apply(&env, "P-1");
    assert_eq!(
        done(&r),
        all(&[
            (1, "merged", "H-0001"),
            (2, "created", "H-0003"),
            (3, "created", "H-0004"),
        ])
    );
    let why = |i: usize| {
        r.json["plan"]["applied"][i]["reason"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert!(
        why(1).contains("would pass intake.max_item_lines (400)"),
        "{}",
        why(1)
    );
    assert!(why(1).ends_with("made one new item instead"), "{}", why(1));
    assert!(why(2).contains("H-0002 is not open"), "{}", why(2));
    assert_eq!(scopes(&env, "H-0001").len(), 1);
    assert_eq!(show(&env, "H-0003")["state"], "backlog");
    // The one meant for an open item follows it; a dropped one has no work
    // to wait for.
    let c = created(&env, "H-0003");
    assert_eq!(c["backlog"]["after"], json!(["H-0001"]));
    assert!(c["request"].as_str().unwrap().starts_with("Follows H-0001"));
    assert_eq!(created(&env, "H-0004")["backlog"].get("after"), None);
}

#[test]
fn a_merge_is_refused_once_its_target_reaches_a_security_path() {
    let env = Env::initialized();
    let config = env.repo.join(".hallmark.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    let rest: String = text
        .lines()
        .filter(|l| !l.starts_with("security_review"))
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(&config, format!("security_review = [\"auth.rs\"]\n{rest}")).unwrap();
    let (_, wt) = env.new_item("Webhooks");
    plan(
        &env,
        &[("Retry", "next")],
        json!([step(&[1], "merge", "H-0001", &[])]),
    );
    commit_file(&wt, "auth.rs", "fn login() {}\n");
    let r = apply(&env, "P-1");
    assert_eq!(done(&r), all(&[(1, "created", "H-0002")]));
    let why = r.json["plan"]["applied"][0]["reason"].as_str().unwrap();
    assert!(why.contains("security_review"), "{why}");
    assert!(scopes(&env, "H-0001").is_empty());
}

#[test]
fn a_parts_work_counts_in_its_parent_and_arrives_with_it() {
    let env = Env::initialized();
    env.new_item("Webhooks");
    let part = env.hall(
        &env.repo,
        &["new", "--title", "Queue", "--parent", "H-0001"],
    );
    assert_eq!(part.code, 0, "{}", part.stdout);
    let wt = PathBuf::from(part.json["worktree"].as_str().unwrap());
    plan(
        &env,
        &[("Retry", "next"), ("Show", "next")],
        json!([
            step(&[1], "merge", "H-0001", &[]),
            step(&[2], "follow_up", "H-0002", &[]),
        ]),
    );
    // The parent's own branch has nothing; its part has 395 lines.
    commit_file(&wt, "big.rs", &"x\n".repeat(395));

    let r = apply(&env, "P-1");
    assert_eq!(
        done(&r),
        all(&[(1, "created", "H-0003"), (2, "created", "H-0004")])
    );
    let why = r.json["plan"]["applied"][0]["reason"].as_str().unwrap();
    assert!(why.contains("intake.max_item_lines (400)"), "{why}");
    assert!(scopes(&env, "H-0001").is_empty());
    assert_eq!(
        created(&env, "H-0004")["backlog"]["after"],
        json!(["H-0001"])
    );
}

#[test]
fn the_reply_says_what_became_of_each_decision() {
    let env = Env::initialized();
    let (_, wt) = env.new_item("Webhooks");
    env.new_item("Export");
    plan(
        &env,
        &[
            ("Show", "next"),
            ("Retry", "next"),
            ("Cap", "next"),
            ("CSV", "next"),
        ],
        json!([
            step(&[1], "new", "", &[]),
            step(&[2], "merge", "H-0001", &[]),
            step(&[3], "merge", "H-0001", &[]),
            step(&[4], "duplicate", "H-0002", &[]),
        ]),
    );
    commit_file(&wt, "big.rs", &"x\n".repeat(330));
    let dropped = env.hall(&env.repo, &["drop", "H-0002", "--reason", "no"]);
    assert_eq!(dropped.code, 0, "{}", dropped.stdout);

    let r = apply(&env, "P-1");
    assert_json_snapshot!("apply_reply", r.json, { ".plan.created_at" => "[time]" });

    // The same reply as a terminal shows it, from what was written.
    forget(&env, &[1, 2, 3, 4]);
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    let text = hallmark::commands::apply::apply(&repo, "P-1").unwrap().text;
    let want = "Applied P-0001. New items are in the backlog.\n\n\
                D1 created H-0003\n   Show\n   it fits\n\
                D2 added to H-0001\n   Retry\n   it fits\n\
                D3 created H-0004\n   Cap\n   \
                H-0001 can't take the request: its 370 changed lines plus an estimated 40 \
                would pass intake.max_item_lines (400); made one new item instead\n\
                D4 already covered by H-0002\n   CSV\n   \
                it fits; H-0002 was dropped since, so use `hall new` if you still want it\n";
    assert!(text.starts_with(want), "{text}");
}

#[test]
fn a_story_without_a_title_is_named_by_its_request() {
    let env = Env::initialized();
    plan(&env, &[("", "next")], json!([step(&[1], "new", "", &[])]));
    apply(&env, "P-1");
    assert_eq!(show(&env, "H-0001")["title"], ", please");
}

#[test]
fn an_interrupted_apply_goes_on_without_doing_anything_twice() {
    let env = Env::initialized();
    env.new_item("Webhooks");
    plan(
        &env,
        &[("Retry", "next"), ("Show", "next"), ("Log", "next")],
        json!([
            step(&[1], "merge", "H-0001", &[]),
            step(&[2], "new", "", &["D1"]),
            step(&[3], "new", "", &["D2"]),
        ]),
    );
    let first = apply(&env, "P-1");
    let whole = done(&first);

    let booked = |id: &str| -> Vec<Value> {
        env.journal(id)
            .into_iter()
            .filter(|e| e["event"] == "planning_cost")
            .map(|e| json!([e["cost_usd"], e["plan"]]))
            .collect()
    };
    let items = ["H-0001", "H-0002", "H-0003"];
    let shares = items.map(&booked);
    assert!(shares.iter().all(|s| s.len() == 1), "{shares:?}");

    // Stopped after it wrote every item, before it booked or recorded any.
    forget(&env, &[1, 2, 3]);
    for id in items {
        let path = env
            .repo
            .join(format!(".git/hallmark/items/{id}/events.jsonl"));
        let text = std::fs::read_to_string(&path).unwrap();
        let kept: String = text
            .lines()
            .filter(|l| !l.contains("\"planning_cost\""))
            .map(|l| format!("{l}\n"))
            .collect();
        std::fs::write(path, kept).unwrap();
    }
    let shown = env.hall(&env.repo, &["plan", "P-1"]);
    assert_eq!(shown.json["plan"]["state"], "proposed");
    let r = apply(&env, "P-1");
    assert_eq!(r.json["changed"], true);
    assert_eq!(done(&r), whole);
    assert_eq!(r.json["plan"]["applied"], first.json["plan"]["applied"]);
    assert_eq!(items.map(&booked), shares);
    // Booked already, it isn't booked again.
    forget(&env, &[1, 2, 3]);
    apply(&env, "P-1");
    assert_eq!(items.map(&booked), shares);

    // Stopped with D3 not made at all: only D3 is made.
    forget(&env, &[2, 3]);
    std::fs::remove_dir_all(env.repo.join(".git/hallmark/items/H-0003")).unwrap();
    assert_eq!(env.hall(&env.repo, &["reindex"]).code, 0);
    let half = env.hall(&env.repo, &["plan", "--open"]);
    assert_eq!(half.json["plans"][0]["id"], "P-0001");
    assert_eq!(done(&apply(&env, "P-1")), whole);
    assert_eq!(scopes(&env, "H-0001").len(), 1);
    assert_eq!(ids(&env), ["H-0001", "H-0002", "H-0003"]);
}

#[test]
fn two_applies_at_once_make_each_item_once() {
    let env = Env::initialized();
    plan(
        &env,
        &[("Retry", "next"), ("Show", "next")],
        json!([step(&[1], "new", "", &[]), step(&[2], "new", "", &["D1"])]),
    );
    let mut changed: Vec<bool> = std::thread::scope(|s| {
        let run = || env.hall(&env.repo, &["plan", "apply", "P-1"]);
        let both = [s.spawn(run), s.spawn(run)];
        both.map(|h| {
            let r = h.join().unwrap();
            assert_eq!(r.code, 0, "{}", r.stdout);
            r.json["changed"].as_bool().unwrap()
        })
        .to_vec()
    });
    changed.sort();
    assert_eq!(changed, [false, true]);
    assert_eq!(ids(&env), ["H-0001", "H-0002"]);
}

#[test]
fn an_unknown_plan_creates_nothing() {
    let env = Env::initialized();
    let r = env.hall(&env.repo, &["plan", "apply", "P-9"]);
    assert_eq!(r.code, 3, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "PLAN_NOT_FOUND");
    assert!(ids(&env).is_empty());
    // An item's ID isn't a plan's.
    let r = env.hall(&env.repo, &["plan", "apply", "H-1"]);
    assert_eq!(r.json["error"]["code"], "USAGE");
}

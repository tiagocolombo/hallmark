//! The backlog (ADR 0068): items with no branch until `hall start`, the
//! limit on work in progress, priorities, and where a started item begins.

#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;

use crate::common::{Env, Reply, commit_file, git, p};
use serde_json::{Value, json};

fn add(env: &Env, title: &str, extra: &[&str]) -> String {
    let mut args = vec!["new", "--title", title, "--backlog"];
    args.extend(extra);
    let r = env.hall(&env.repo, &args);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["state"], "backlog", "{}", r.stdout);
    r.json["id"].as_str().unwrap().to_string()
}

fn ok(env: &Env, args: &[&str]) -> Reply {
    let r = env.hall(&env.repo, args);
    assert_eq!(r.code, 0, "{args:?}: {}", r.stdout);
    r
}

fn refused(env: &Env, args: &[&str], code: &str) -> Reply {
    let r = env.hall(&env.repo, args);
    assert_eq!(r.json["error"]["code"], code, "{args:?}: {}", r.stdout);
    assert!(!r.json["error"]["next"].as_array().unwrap().is_empty());
    r
}

/// The reply as a terminal shows it.
fn text(r: hallmark::error::Result<hallmark::output::Response>) -> String {
    r.unwrap().text
}

fn status_text(env: &Env, id: Option<&str>) -> String {
    text(hallmark::commands::status::status(
        &env.repo, id, false, true, false,
    ))
}

fn branches(env: &Env) -> usize {
    git(&env.repo, &["branch", "--list"]).lines().count()
}

fn wip(env: &Env, n: u32) {
    let f = env.repo.join(".hallmark.toml");
    let s = std::fs::read_to_string(&f).unwrap_or_default();
    std::fs::write(f, format!("{s}\n[plan]\nwip = {n}\n")).unwrap();
}

#[test]
fn a_backlog_item_gets_its_branch_when_it_starts() {
    let env = Env::initialized();
    let before = branches(&env);
    let id = add(&env, "Retry webhooks", &[]);
    assert_eq!(branches(&env), before);
    let shown = ok(&env, &["status", &id]).json;
    assert_eq!(
        (&shown["branch"], &shown["worktree"]),
        (&json!(""), &json!(""))
    );
    assert_eq!(shown["now"]["status"], "backlog");
    // Nothing moves it by itself, so watching it returns at once.
    let watched = ok(&env, &["watch", &id, "--timeout", "10m"]);
    assert_ne!(watched.json["stopped"], "timeout", "{}", watched.stdout);

    // It has no worktree, so it is never the item of the directory you are in.
    let r = refused(&env, &["ready"], "NO_ITEM");
    assert_eq!(r.code, 3);
    // Nor can it be reviewed or pulled back before it starts.
    refused(&env, &["ready", &id], "WRONG_STATE");
    refused(&env, &["pull-back", &id], "WRONG_STATE");

    let r = ok(&env, &["start", &id]);
    assert_eq!(r.json["state"], "development");
    assert_eq!(r.json["started"], true);
    assert_eq!(r.json["base"], "main");
    assert_eq!(r.json["stacked_on"], Value::Null);
    assert_eq!(
        r.json["reason"],
        "from the latest main: it waits for nothing"
    );
    let wt = PathBuf::from(r.json["worktree"].as_str().unwrap());
    let branch = r.json["branch"].as_str().unwrap();
    assert!(branch.contains(&id), "{branch}");
    assert_eq!(git(&wt, &["branch", "--show-current"]), branch);
    assert_eq!(
        git(&wt, &["rev-parse", "HEAD"]),
        git(&env.repo, &["rev-parse", "main"])
    );
    let kinds: Vec<Value> = env
        .journal(&id)
        .iter()
        .map(|e| e["event"].clone())
        .collect();
    assert_eq!(kinds, ["created", "started"]);

    // Starting it again changes nothing.
    let again = ok(&env, &["start", &id]);
    assert_eq!(again.json["started"], false);
    assert_eq!(env.journal(&id).len(), 2);
}

#[test]
fn continuing_a_backlog_item_starts_it() {
    let env = Env::initialized();
    let id = add(&env, "A", &[]);
    let r = ok(&env, &["continue", &id]);
    assert_eq!(
        (&r.json["state"], &r.json["started"]),
        (&json!("development"), &json!(true))
    );
}

#[test]
fn the_plan_is_kept_on_the_item() {
    let env = Env::initialized();
    let first = add(&env, "First", &[]);
    let script = env.script(json!([
        {"role": "pm", "structured": {
            "title": "Cap retries", "criteria": ["A retry stops after 6 attempts"],
            "priority": "later", "duplicate_of": "", "reason": "r"}},
        {"role": "intake", "structured": {
            "decision": "follow_up", "target": first, "parallel": false, "reason": "builds on it",
            "parts": [], "paths": ["src/a.rs"], "estimate_lines": 120}},
    ]));
    let r = env.hall_fake(&env.repo, &script, &["new", "Stop at 6", "--backlog"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["state"], "backlog");
    assert_eq!(r.json["priority"], "later");
    assert_eq!(r.json["estimate_lines"], 120);
    // What the Lead has it follow is what it waits for.
    assert_eq!(r.json["after"], json!([first]));
    assert_eq!(
        r.json["open"],
        format!("hall start {}", r.json["id"].as_str().unwrap())
    );
    let created = &env.journal(r.json["id"].as_str().unwrap())[0];
    assert_eq!(
        created["criteria"],
        json!(["A retry stops after 6 attempts"])
    );
    assert!(created["request"].as_str().unwrap().ends_with("Stop at 6"));
    assert_eq!(created["backlog"]["estimate_lines"], 120);
}

#[test]
fn a_split_request_is_one_item_in_the_backlog() {
    let env = Env::initialized();
    let part = |t: &str, path: &str| json!({"title": t, "request": t, "paths": [path]});
    let script = env.script(json!([
        {"role": "pm", "structured": {"title": "Both", "criteria": ["c"], "priority": "next",
            "duplicate_of": "", "reason": "r"}},
        {"role": "intake", "structured": {"decision": "new", "target": "", "parallel": true,
            "reason": "disjoint", "parts": [part("A", "a/"), part("B", "b/")],
            "paths": ["a/", "b/"], "estimate_lines": 50}},
    ]));
    let r = env.hall_fake(&env.repo, &script, &["new", "Do both", "--backlog"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["plan"]["parallel"], false);
    assert_eq!(
        r.json["plan"]["reason"],
        "disjoint; kept as one item in the backlog"
    );
    assert_eq!(
        ok(&env, &["status", "--all"]).json["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn the_limit_counts_items_in_progress() {
    let env = Env::initialized();
    wip(&env, 2);
    let (a, _) = env.new_item("One");
    let (b, _) = env.new_item("Two");
    // A parallel part counts with its parent.
    ok(&env, &["new", "--title", "Part", "--parent", &a]);
    let c = add(&env, "Three", &[]);
    let before = branches(&env);
    let r = refused(&env, &["start", &c], "WIP_FULL");
    assert_eq!(r.code, 4);
    assert_eq!(
        r.json["error"]["message"],
        format!("2 in progress, and [plan] wip allows 2: {a} (development), {b} (development)")
    );
    refused(&env, &["next", "--start"], "WIP_FULL");
    assert_eq!(branches(&env), before);
    assert_eq!(ok(&env, &["status", &c]).json["state"], "backlog");
    ok(&env, &["start", &c, "--force"]);

    // Room again: an item left, and the limit of 0 is none at all.
    let d = add(&env, "Four", &[]);
    ok(&env, &["drop", &b, "--reason", "no"]);
    ok(&env, &["drop", &c, "--reason", "no"]);
    ok(&env, &["start", &d]);
}

/// Runs `hall <args>` twice at the same time.
fn at_once(env: &Env, args: [&[&str]; 2]) -> [Value; 2] {
    let run = |a: &[&str]| {
        let mut c = env.std_cmd(&env.repo);
        c.arg("--json").args(a).stdout(std::process::Stdio::piped());
        c.spawn().unwrap()
    };
    args.map(run)
        .map(|c| serde_json::from_slice(&c.wait_with_output().unwrap().stdout).unwrap())
}

#[test]
fn two_starts_at_once_do_not_share_a_place_or_an_item() {
    let env = Env::initialized();
    wip(&env, 1);
    let ids = [add(&env, "A", &[]), add(&env, "B", &[])];
    let got = at_once(&env, [&["start", &ids[0]], &["start", &ids[1]]]);
    let full = got.iter().filter(|r| r["error"]["code"] == "WIP_FULL");
    assert_eq!(full.count(), 1, "{got:?}");

    let env = Env::initialized();
    let ids = [add(&env, "A", &[]), add(&env, "B", &[])];
    let mut got = at_once(&env, [&["next", "--start"], &["next", "--start"]])
        .map(|r| r["id"].as_str().unwrap_or_default().to_string());
    got.sort();
    assert_eq!(got, ids);
}

#[test]
fn no_limit_at_zero_and_three_by_default() {
    for (set, fits) in [(Some(0), true), (None, false)] {
        let env = Env::initialized();
        if let Some(n) = set {
            wip(&env, n);
        }
        for t in ["One", "Two", "Three"] {
            let id = add(&env, t, &[]);
            ok(&env, &["start", &id]);
        }
        let id = add(&env, "Four", &[]);
        let r = env.hall(&env.repo, &["start", &id]);
        assert_eq!(r.code == 0, fits, "{}", r.stdout);
    }
}

#[test]
fn an_item_waits_for_the_ones_before_it() {
    let env = Env::initialized();
    let a = add(&env, "First", &[]);
    let b = add(&env, "Second", &["--after", &a]);
    let r = refused(&env, &["start", &b, "--force"], "WAITING");
    assert_eq!(r.code, 4);
    assert_eq!(
        r.json["error"]["message"],
        format!("{b} waits for {a} (it is in backlog)")
    );
    let list = ok(&env, &["status", "--open"]).json;
    assert_eq!(list["items"][1]["waits_for"], json!([a]));

    // Dropped, it holds nothing up any more.
    ok(&env, &["drop", &a, "--reason", "not needed"]);
    let list = ok(&env, &["status", "--open"]).json;
    assert_eq!(list["items"][0].get("waits_for"), None);
    let r = ok(&env, &["start", &b]);
    assert_eq!(
        r.json["reason"],
        format!("from the latest main: {a} was dropped")
    );

    let gone = env.hall(
        &env.repo,
        &["new", "--title", "x", "--backlog", "--after", "H-0099"],
    );
    assert_eq!(gone.json["error"]["code"], "ITEM_NOT_FOUND");
    let alone = env.hall(&env.repo, &["new", "--title", "x", "--after", &a]);
    assert_eq!(alone.code, 2, "{}", alone.stdout);
}

#[test]
fn next_start_takes_the_first_that_can_start_by_priority() {
    let env = Env::initialized();
    wip(&env, 10);
    let a = add(&env, "A", &[]);
    let b = add(&env, "B", &[]);
    let c = add(&env, "C", &["--after", &a]);
    let d = add(&env, "D", &[]);
    ok(&env, &["plan", "prioritize", &a, "later"]);
    ok(&env, &["plan", "prioritize", &c, "now"]);
    let list = ok(&env, &["status", "--open"]).json;
    let ids: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [&c, &b, &d, &a]);
    // C is first but waits for A.
    let next = || ok(&env, &["next", "--start"]).json;
    for want in [&b, &d, &a] {
        assert_eq!(next()["id"], want.as_str());
    }
    let none = next();
    assert_eq!(none["started"], false);
    assert_eq!(none["waiting"], json!([{"id": c, "waits_for": [a]}]));
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    let s = text(hallmark::commands::start::next(&repo));
    let want = format!(
        "Nothing can start yet.
  {c} waits for {a}
"
    );
    assert!(s.starts_with(&want), "{s}");
    // A role or --start, never neither or both.
    assert_eq!(env.hall(&env.repo, &["next"]).code, 2);
    let both = env.hall(&env.repo, &["next", "--start", "--role", "fixer"]);
    assert_eq!(both.code, 2);
}

#[test]
fn your_priority_is_recorded_once() {
    let env = Env::initialized();
    let id = add(&env, "A", &[]);
    let r = ok(&env, &["plan", "prioritize", &id, "now"]);
    assert_eq!(
        (&r.json["priority"], &r.json["changed"]),
        (&json!("now"), &json!(true))
    );
    let r = ok(&env, &["plan", "prioritize", &id, "now"]);
    assert_eq!(r.json["changed"], false);
    let e = env.journal(&id).pop().unwrap();
    assert_eq!(
        (&e["event"], &e["by"]),
        (&json!("prioritized"), &json!("you"))
    );
    assert_eq!(env.journal(&id).len(), 2);
    ok(&env, &["drop", &id, "--reason", "no"]);
    refused(&env, &["plan", "prioritize", &id, "later"], "WRONG_STATE");
}

#[test]
fn the_text_replies_read_well() {
    let env = Env::initialized();
    let a = add(&env, "First", &[]);
    let b = add(&env, "Second", &["--after", &a]);
    env.new_item("Busy");
    let s = status_text(&env, None);
    assert!(s.contains("1 open · 2 in the backlog · inbox 0"), "{s}");
    assert!(s.contains("BACKLOG (2)"), "{s}");
    assert!(
        s.contains(&format!("{b} Second · next · waits for {a}")),
        "{s}"
    );
    let s = status_text(&env, Some(&b));
    assert!(s.contains(&format!("  after     {a}\n")), "{s}");
    assert!(!s.contains("  branch "), "{s}");
    let s = text(hallmark::commands::start::start(
        &env.repo,
        hallmark::cli::StartArgs {
            id: a.clone(),
            force: false,
        },
    ));
    assert!(s.starts_with(&format!("Started {a}.")), "{s}");
    assert!(s.contains("  start     from the latest main"), "{s}");
    let r = ok(&env, &["drop", &b, "--reason", "no"]);
    assert_eq!(r.json["note"], "Dropped. The journal is kept.");
    let empty = Env::initialized();
    let repo = hallmark::repo::Repo::discover(&empty.repo).unwrap();
    let s = text(hallmark::commands::start::next(&repo));
    assert!(
        s.starts_with(
            "The backlog is empty.
"
        ),
        "{s}"
    );
}

#[test]
fn a_session_binds_to_the_item_it_starts_not_to_the_backlog() {
    let env = Env::initialized();
    let run = |cmd: &str, r: &Reply| {
        let r = env.hook(
            "PostToolUse",
            &json!({"session_id": "s1", "cwd": p(&env.repo), "hook_event_name": "PostToolUse",
                    "tool_name": "Bash", "tool_input": {"command": cmd},
                    "tool_response": {"stdout": r.stdout}}),
        );
        assert_eq!(r.code, 0);
    };
    let bound = |id: &str| {
        env.journal(id)
            .iter()
            .any(|e| e["event"] == "session_bound")
    };
    let made = env.hall(&env.repo, &["new", "--title", "A", "--backlog"]);
    let id = made.json["id"].as_str().unwrap().to_string();
    run("hall new --title A --backlog", &made);
    assert!(!bound(&id));
    let started = env.hall(&env.repo, &["next", "--start"]);
    run("hall next --start", &started);
    assert!(bound(&id));
}

fn scripted(env: &Env, decision: &str, target: &str) -> Value {
    let script = env.script(json!([
        {"role": "pm", "structured": {"title": "Log attempts", "criteria": ["Each is logged"],
            "priority": "next", "duplicate_of": "", "reason": "r"}},
        {"role": "intake", "structured": {"decision": decision, "target": target,
            "parallel": false, "reason": "same file", "parts": [], "paths": ["src/a.rs"],
            "estimate_lines": 20}},
    ]));
    let r = env.hall_fake(&env.repo, &script, &["new", "Log attempts", "--backlog"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    r.json
}

#[test]
fn a_merge_planned_for_later_is_its_own_backlog_item() {
    let env = Env::initialized();
    let (busy, _) = env.new_item("Retries");
    let events = env.journal(&busy).len();
    let r = scripted(&env, "merge", &busy);
    assert_eq!(
        (&r["state"], &r["created"]),
        (&json!("backlog"), &json!(true))
    );
    assert_ne!(r["id"], busy.as_str());
    assert_eq!(r["after"], json!([busy]));
    assert_eq!(
        r["plan"]["reason"],
        format!("same file; kept for the backlog, not added to {busy}")
    );
    assert_eq!(env.journal(&busy).len(), events);
}

#[test]
fn following_a_part_waits_for_its_parent() {
    let env = Env::initialized();
    let (parent, _) = env.new_item("Parent");
    let part = ok(&env, &["new", "--title", "Part", "--parent", &parent]).json;
    let r = scripted(&env, "follow_up", part["id"].as_str().unwrap());
    assert_eq!(r["after"], json!([parent]));
}

#[test]
fn a_long_backlog_does_not_hide_work_in_progress() {
    let env = Env::initialized();
    let (busy, _) = env.new_item("Busy");
    for n in 0..26 {
        add(&env, &format!("Later {n}"), &[]);
    }
    let (newer, _) = env.new_item("Newer");
    // A diff against an empty branch would show this on a backlog card.
    git(&env.repo, &["switch", "-q", "-c", "other"]);
    commit_file(&env.repo, "other.txt", "not on main");
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    let board = hallmark::board::open(&repo);
    assert_eq!(board.len(), 25);
    assert_eq!(board[0].id.to_string(), busy);
    assert_eq!(board[1].id.to_string(), newer);
    assert!(
        board[2..]
            .iter()
            .all(|c| c.changed.is_empty() && c.lines == 0)
    );
    let r = env.hook(
        "SessionStart",
        &json!({"session_id": "s1", "cwd": p(&env.repo), "hook_event_name": "SessionStart",
                "source": "startup"}),
    );
    assert!(
        r.stdout.contains(&format!(
            "Open items: {busy} Busy (development); {newer} Newer (development); "
        )),
        "{}",
        r.stdout
    );
}

/// A hook that fails after the branch and worktree are made.
#[cfg(unix)]
#[test]
fn a_start_that_fails_can_be_run_again() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::initialized();
    let id = add(&env, "A", &[]);
    let hook = env.repo.join(".git/hooks/post-checkout");
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let before = branches(&env);
    refused(&env, &["start", &id], "COMMAND_FAILED");
    assert_eq!(branches(&env), before);
    std::fs::remove_file(&hook).unwrap();
    let r = ok(&env, &["start", &id]);
    assert_eq!(r.json["started"], true);

    // Left by a start that was killed: the hints clear it, not a new item.
    let b = add(&env, "B", &[]);
    let branch = r.json["branch"].as_str().unwrap();
    let left = branch.replace(&id, &b).replace("-a", "-b");
    git(&env.repo, &["branch", &left]);
    let r = refused(&env, &["start", &b], "WRONG_STATE");
    let next = r.json["error"]["next"].to_string();
    assert!(next.contains(&format!("git branch -D {left}")), "{next}");
    assert!(next.contains(&format!("hall start {b}")), "{next}");
}

#[test]
fn the_start_reply_says_what_to_build() {
    let env = Env::initialized();
    let made = scripted(&env, "new", "");
    let id = made["id"].as_str().unwrap();
    let r = ok(&env, &["next", "--start"]).json;
    assert_eq!(r["request"], "Log attempts");
    assert_eq!(r["criteria"], json!(["Each is logged"]));
    let wt = r["worktree"].as_str().unwrap();
    let open = r["open"].as_str().unwrap();
    assert!(
        open.starts_with("cd ") && open.ends_with(" && claude"),
        "{open}"
    );
    assert!(open.contains(wt), "{open}");
    let next: Vec<&str> = r["next"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(format!("{} && claude", next[0]), open);
    assert!(
        next.iter().any(|n| n.starts_with("hall propose-ready")),
        "{next:?}"
    );
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    assert!(repo.hall.load_item(id.parse().unwrap()).is_ok());
    let s = text(hallmark::commands::start::start(
        &env.repo,
        hallmark::cli::StartArgs {
            id: id.to_string(),
            force: false,
        },
    ));
    assert!(s.contains("Request:\nLog attempts\n"), "{s}");
    assert!(
        s.contains("Acceptance criteria:\n- Each is logged\n"),
        "{s}"
    );
}

/// Stacking needs a PR: `gh` is a fake shell script.
#[cfg(unix)]
mod stacked {
    use super::*;
    use crate::c_support::{append, hallmarked_item_with};
    use hallmark::event::Body;

    const URL: &str = "https://github.com/acme/app/pull/1";

    fn fake_gh(env: &Env) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = env.root.join("gh-fake");
        std::fs::create_dir_all(&dir).unwrap();
        let gh = dir.join("gh");
        let d = p(&dir);
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> '{d}/calls'\nf='{d}/pr-'\"${{3##*/}}\".json\n[ -f \"$f\" ] || f='{d}/pr.json'\ncase \"$1\" in api) echo '[]' ;; *) cat \"$f\" ;; esac\n"
        );
        std::fs::write(&gh, script).unwrap();
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        gh
    }

    fn pr(gh: &Path, state: &str, base: &str, oid: &str) {
        let v = json!({"headRefOid": oid, "isCrossRepository": false, "number": 1, "url": URL,
                       "title": "t", "body": "", "state": state, "headRefName": "x",
                       "baseRefName": base, "reviews": [], "comments": []});
        std::fs::write(gh.parent().unwrap().join("pr.json"), v.to_string()).unwrap();
    }

    /// PR `n` alone, as GitHub has it; a merged one landed as `merged_as`.
    fn pr_n(gh: &Path, n: u32, state: &str, base: &str, oid: &str, merged_as: &str) {
        let merge = (!merged_as.is_empty()).then(|| json!({"oid": merged_as}));
        let v = json!({"headRefOid": oid, "number": n, "url": url(n), "title": "t",
                       "state": state, "baseRefName": base, "mergeCommit": merge});
        let file = gh.parent().unwrap().join(format!("pr-{n}.json"));
        std::fs::write(file, v.to_string()).unwrap();
    }

    fn url(n: u32) -> String {
        format!("https://github.com/acme/app/pull/{n}")
    }

    fn gh_run(env: &Env, gh: &Path, args: &[&str]) -> Value {
        let out = env
            .cmd(&env.repo)
            .env("HALL_GH", gh)
            .arg("--json")
            .args(args)
            .output()
            .unwrap();
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn shipped(env: &Env) -> (String, String) {
        ship(env, "Below", URL)
    }

    fn ship(env: &Env, title: &str, url: &str) -> (String, String) {
        // Its own message: the same commit in the same second is the same SHA.
        let (id, _wt, sha) = hallmarked_item_with(env, title, Some(title));
        let body = Body::Shipped {
            sha: sha.clone(),
            pr_url: Some(url.into()),
        };
        append(env, &id, "shipper", body);
        (id, sha)
    }

    /// A shipped item whose PR is open, and one in the backlog after it.
    fn waiting_on_a_pr(env: &Env) -> (PathBuf, String, String, String) {
        let gh = fake_gh(env);
        let (below, sha) = shipped(env);
        let id = add(env, "Second", &["--after", &below]);
        (gh, below, sha, id)
    }

    #[test]
    fn it_stacks_on_the_open_pr_it_waits_for() {
        let env = Env::initialized();
        let (gh, below, sha, id) = waiting_on_a_pr(&env);
        let branch = env.journal(&below)[0]["branch"]
            .as_str()
            .unwrap()
            .to_string();
        pr(&gh, "OPEN", "main", &sha);
        let r = gh_run(&env, &gh, &["next", "--start"]);
        assert_eq!(r["id"], id.as_str(), "{r}");
        assert_eq!(r["stacked_on"], below.as_str());
        assert_eq!(r["base"], branch.as_str());
        assert_eq!(
            r["reason"],
            format!("stacked on {below}: its PR {URL} is still open")
        );
        let wt = PathBuf::from(r["worktree"].as_str().unwrap());
        assert_eq!(git(&wt, &["rev-parse", "HEAD"]), sha);
    }

    #[test]
    fn it_starts_from_the_base_once_that_pr_merged_or_went_elsewhere() {
        for (state, base, why) in [
            ("MERGED", "main", "is merged"),
            ("CLOSED", "main", "'s PR was closed"),
            ("OPEN", "release", "'s PR now targets release"),
        ] {
            let env = Env::initialized();
            let (gh, below, sha, id) = waiting_on_a_pr(&env);
            let tip = commit_file(&env.repo, "later.txt", "on main");
            pr(&gh, state, base, &sha);
            let r = gh_run(&env, &gh, &["start", &id]);
            assert_eq!(r["base"], "main", "{r}");
            assert_eq!(r["stacked_on"], Value::Null);
            let reason = r["reason"].as_str().unwrap();
            assert!(reason.contains(&below) && reason.ends_with(why), "{reason}");
            let wt = PathBuf::from(r["worktree"].as_str().unwrap());
            assert_eq!(
                git(&wt, &["rev-parse", "HEAD"]),
                git(&env.repo, &["rev-parse", "main"])
            );
            assert!(!tip.is_empty());
        }
    }

    #[test]
    fn it_starts_from_origins_base_not_the_local_one_or_head() {
        let env = Env::initialized();
        crate::c_support::bare_remote(&env);
        let behind = git(&env.repo, &["rev-parse", "main"]);
        let ahead = commit_file(&env.repo, "theirs.txt", "on origin only");
        git(&env.repo, &["push", "-q", "origin", "main"]);
        git(&env.repo, &["reset", "-q", "--hard", &behind]);
        git(&env.repo, &["switch", "-q", "-c", "other"]);
        commit_file(&env.repo, "other.txt", "not on main");
        let id = add(&env, "A", &[]);
        let r = ok(&env, &["start", &id]);
        let wt = PathBuf::from(r.json["worktree"].as_str().unwrap());
        assert_eq!(git(&wt, &["rev-parse", "HEAD"]), ahead);
    }

    #[test]
    fn it_waits_when_the_pr_moved_since_its_review() {
        let env = Env::initialized();
        let (gh, below, _, id) = waiting_on_a_pr(&env);
        pr(
            &gh,
            "OPEN",
            "main",
            "0123456789012345678901234567890123456789",
        );
        let r = gh_run(&env, &gh, &["start", &id]);
        assert_eq!(r["error"]["code"], "WAITING", "{r}");
        assert!(r["error"]["message"].as_str().unwrap().contains(&below));
    }

    #[test]
    fn two_items_after_one_pr_read_it_once() {
        let env = Env::initialized();
        let (gh, below, _, _) = waiting_on_a_pr(&env);
        add(&env, "Third", &["--after", &below]);
        pr(
            &gh,
            "OPEN",
            "main",
            "0123456789012345678901234567890123456789",
        );
        let r = gh_run(&env, &gh, &["next", "--start"]);
        assert_eq!(r["waiting"].as_array().unwrap().len(), 2, "{r}");
        let calls = std::fs::read_to_string(gh.parent().unwrap().join("calls")).unwrap();
        assert_eq!(calls.matches("pr view").count(), 1, "{calls}");
    }

    fn branch_of(env: &Env, id: &str) -> String {
        env.journal(id)[0]["branch"].as_str().unwrap().to_string()
    }

    /// Ships H-0002, cut from a main that took H-0001's branch with `how` and
    /// then removed its file, so H-0002 can add it again. Main is put back
    /// unless `keep`.
    fn ship_on(env: &Env, how: &[&str], keep: bool) -> (String, String) {
        let main = git(&env.repo, &["rev-parse", "main"]);
        git(&env.repo, how);
        git(&env.repo, &["rm", "-q", "retry.rs"]);
        git(&env.repo, &["commit", "-q", "-m", "drop"]);
        let upper = ship(env, "Upper", &url(2));
        if !keep {
            git(&env.repo, &["reset", "-q", "--hard", &main]);
        }
        upper
    }

    #[test]
    fn of_two_stacked_prs_it_starts_from_the_upper_one() {
        let env = Env::initialized();
        let gh = fake_gh(&env);
        let (low, low_sha) = shipped(&env);
        let below = branch_of(&env, &low);
        let (top, top_sha) = ship_on(&env, &["merge", "-q", "--ff-only", &below], false);
        let id = add(&env, "Third", &["--after", &format!("{low},{top}")]);
        pr_n(&gh, 1, "OPEN", "main", &low_sha, "");
        pr_n(&gh, 2, "OPEN", "main", &top_sha, "");
        let r = gh_run(&env, &gh, &["start", &id]);
        assert_eq!(r["stacked_on"], top.as_str(), "{r}");
        assert_eq!(r["base"], branch_of(&env, &top).as_str());
    }

    /// H-0001 is squash-merged; H-0002's PR is open; H-0003 waits for both.
    #[test]
    fn after_a_merge_it_stacks_only_on_a_branch_with_the_merged_work() {
        for cut_after in [false, true] {
            let env = Env::initialized();
            let gh = fake_gh(&env);
            let (low, low_sha) = shipped(&env);
            let below = branch_of(&env, &low);
            let before = (!cut_after).then(|| ship(&env, "Upper", &url(2)));
            git(&env.repo, &["merge", "-q", "--squash", &below]);
            git(&env.repo, &["commit", "-q", "-m", "squashed"]);
            let squashed = git(&env.repo, &["rev-parse", "HEAD"]);
            // Already on the squashed main: only the file is in the way.
            let (top, top_sha) = before
                .unwrap_or_else(|| ship_on(&env, &["reset", "-q", "--hard", &squashed], true));
            let body = Body::Delivered {
                pr_url: URL.into(),
                outcome: "merged".into(),
            };
            append(&env, &low, "delivery", body);
            let id = add(&env, "Third", &["--after", &format!("{low},{top}")]);
            pr_n(&gh, 1, "MERGED", "main", &low_sha, &squashed);
            pr_n(&gh, 2, "OPEN", "main", &top_sha, "");
            let r = gh_run(&env, &gh, &["start", &id]);
            if cut_after {
                assert_eq!(r["stacked_on"], top.as_str(), "{r}");
            } else {
                assert_eq!(r["error"]["code"], "WAITING", "{r}");
                let why = r["error"]["message"].as_str().unwrap();
                assert!(why.contains(&format!("{top} (its PR")), "{why}");
                assert!(why.contains(&format!("{low} is merged")), "{why}");
            }
        }
    }

    #[test]
    fn a_pr_merged_into_the_branch_below_waits_for_that_item() {
        let env = Env::initialized();
        let gh = fake_gh(&env);
        let (low, low_sha) = shipped(&env);
        let below = branch_of(&env, &low);
        let (top, top_sha) = ship_on(&env, &["merge", "-q", "--ff-only", &below], false);
        let id = add(&env, "Third", &["--after", &top]);
        pr_n(&gh, 1, "OPEN", "main", &low_sha, "");
        pr_n(&gh, 2, "MERGED", &below, &top_sha, "");
        let r = gh_run(&env, &gh, &["start", &id]);
        assert_eq!(r["error"]["code"], "WAITING", "{r}");
        let why = r["error"]["message"].as_str().unwrap();
        assert!(why.contains(&format!("{low} isn't merged yet")), "{why}");
        pr_n(&gh, 1, "MERGED", "main", &low_sha, "");
        let r = gh_run(&env, &gh, &["start", &id]);
        assert_eq!(r["base"], "main", "{r}");
    }
}

/// One pass of the daemon's autopilot.
fn autopilot(env: &Env) -> Value {
    // No steps: any model run would be an error.
    let script = env.script(json!([]));
    let args = ["daemon", "run", "--once", "--only", "autopilot"];
    let r = env.hall_fake(&env.repo, &script, &args);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(env.fake_calls().is_empty());
    r.json["steps"][0].clone()
}

fn state(env: &Env, id: &str) -> String {
    let r = ok(env, &["status", id]);
    r.json["state"].as_str().unwrap().to_string()
}

#[test]
fn autopilot_starts_the_backlog_in_order_within_the_limit() {
    let env = Env::initialized();
    wip(&env, 2);
    let later = add(&env, "Later", &[]);
    let first = add(&env, "First", &[]);
    let after = add(&env, "After", &["--after", &first]);
    let second = add(&env, "Second", &[]);
    ok(&env, &["plan", "prioritize", &later, "later"]);
    ok(&env, &["plan", "prioritize", &after, "now"]);

    // An existing repository is on assisted: nothing starts, and nothing
    // starts on manual either.
    let level = ok(&env, &["config", "get", "autopilot"]).json["entries"][0].clone();
    assert_eq!(
        (&level["value"], &level["source"]),
        (&json!("assisted"), &json!("default"))
    );
    assert_eq!(autopilot(&env)["progress"], "idle");
    ok(&env, &["config", "set", "autopilot", "manual"]);
    assert_eq!(autopilot(&env)["progress"], "idle");

    // `after` comes first but waits for `first`, so it is skipped.
    ok(&env, &["config", "set", "autopilot", "autopilot"]);
    let step = autopilot(&env);
    assert!(step["what"].as_str().unwrap().contains(&first), "{step}");
    let started = env.journal(&first).pop().unwrap();
    assert_eq!(
        (&started["event"], &started["actor"]),
        (&json!("started"), &json!("autopilot"))
    );
    autopilot(&env);
    assert_eq!(state(&env, &second), "development");

    // Two are in progress: the next waits until a place frees up.
    assert_eq!(autopilot(&env)["progress"], "idle");
    assert_eq!(state(&env, &after), "backlog");
    ok(&env, &["drop", &first, "--reason", "not needed"]);
    autopilot(&env);
    assert_eq!(state(&env, &after), "development");
    assert_eq!(autopilot(&env)["progress"], "idle");

    // 0: no limit.
    ok(&env, &["config", "set", "plan.wip", "0"]);
    autopilot(&env);
    assert_eq!(state(&env, &later), "development");
}

#[test]
fn an_item_that_cannot_start_is_held_and_the_next_one_starts() {
    let env = Env::initialized();
    ok(&env, &["config", "set", "autopilot", "autopilot"]);
    let stuck = add(&env, "Stuck", &[]);
    let next = add(&env, "Next", &[]);
    let branch = format!("hm/{stuck}-stuck");
    git(&env.repo, &["branch", &branch]);

    let step = autopilot(&env);
    assert!(step["what"].as_str().unwrap().contains("held"), "{step}");
    assert_eq!(state(&env, &stuck), "backlog");
    let step = autopilot(&env);
    assert!(step["what"].as_str().unwrap().contains(&next), "{step}");
    // It says how to clear it, and offers nothing that refuses it.
    let inbox = ok(&env, &["inbox"]).json.to_string();
    assert!(
        inbox.contains(&format!("git branch -D {branch}")),
        "{inbox}"
    );
    for reply in [inbox, ok(&env, &["status", &stuck]).json.to_string()] {
        assert!(reply.contains(&format!("hall start {stuck}")), "{reply}");
        assert!(reply.contains(&format!("hall drop {stuck}")), "{reply}");
        assert!(!reply.contains("pull-back"), "{reply}");
    }
    // Held, it isn't tried again until someone releases it.
    assert_eq!(autopilot(&env)["progress"], "idle");
    git(&env.repo, &["branch", "-D", &branch]);
    ok(&env, &["retry", &stuck, "--reason", "removed the branch"]);
    autopilot(&env);
    assert_eq!(state(&env, &stuck), "development");
}

#[test]
fn an_item_whose_worktree_fails_is_held_once_another_starts() {
    let env = Env::initialized();
    ok(&env, &["config", "set", "autopilot", "autopilot"]);
    let stuck = add(&env, "Stuck", &[]);
    let next = add(&env, "Next", &[]);
    leftover(&env, &stuck);

    let step = autopilot(&env);
    let what = step["what"].as_str().unwrap();
    assert!(what.contains(&format!("{stuck} held")), "{step}");
    assert_eq!(state(&env, &next), "development");
    assert_eq!(state(&env, &stuck), "backlog");
    // The advice is what clears it, not the command's own checks.
    let inbox = ok(&env, &["inbox"]).json.to_string();
    assert!(inbox.contains("couldn't start"), "{inbox}");
    assert!(
        inbox.contains(&format!("then run `hall retry {stuck}`")),
        "{inbox}"
    );
    assert!(!inbox.contains("To clear it"), "{inbox}");
}

/// A folder left where an item's worktree goes, so its start fails.
fn leftover(env: &Env, id: &str) {
    let name = env.repo.file_name().unwrap().to_string_lossy();
    let folder = env.repo.with_file_name(format!("{name}-{id}"));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("left"), "x").unwrap();
}

#[test]
fn one_look_tries_a_third_item_after_two_fail() {
    let env = Env::initialized();
    ok(&env, &["config", "set", "autopilot", "autopilot"]);
    let ids = ["A", "B", "C"].map(|t| add(&env, t, &[]));
    leftover(&env, &ids[0]);
    leftover(&env, &ids[1]);

    let step = autopilot(&env);
    let what = step["what"].as_str().unwrap();
    for id in &ids[..2] {
        assert!(what.contains(&format!("{id} held")), "{step}");
    }
    assert_eq!(state(&env, &ids[2]), "development");
}

#[test]
fn the_next_look_begins_behind_three_that_failed() {
    let env = Env::initialized();
    wip(&env, 0);
    let ids = ["A", "B", "C", "D", "E"].map(|t| add(&env, t, &[]));
    for id in &ids[..3] {
        leftover(&env, id);
    }
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    let mut after = None;
    let mut look = || hallmark::commands::start::on_autopilot(&repo, &mut after);

    // Three at most: the fourth isn't tried, and nothing is held.
    assert!(look().is_err());
    assert_eq!(state(&env, &ids[3]), "backlog");
    let inbox = ok(&env, &["inbox"]).json.to_string();
    assert!(!inbox.contains("couldn't start"), "{inbox}");

    assert!(look().unwrap().unwrap().1);
    assert_eq!(state(&env, &ids[3]), "development");
    // Back in order: the three get another try, then the fifth its turn.
    assert!(look().is_err());
    assert!(look().unwrap().unwrap().1);
    assert_eq!(state(&env, &ids[4]), "development");
}

#[test]
fn a_failure_every_item_would_hit_holds_none_of_them() {
    let env = Env::initialized();
    ok(&env, &["config", "set", "autopilot", "autopilot"]);
    let a = add(&env, "A", &[]);
    let b = add(&env, "B", &[]);
    let f = env.repo.join(".hallmark.toml");
    let good = std::fs::read_to_string(&f).unwrap_or_default();
    let broken: Vec<&str> = good
        .lines()
        .map(|l| match l.starts_with("worktree =") {
            true => "worktree = \"exit 1\"",
            false => l,
        })
        .collect();
    std::fs::write(&f, broken.join("\n")).unwrap();

    for _ in 0..2 {
        let step = autopilot(&env);
        assert!(step["error"].is_string(), "{step}");
    }
    let inbox = ok(&env, &["inbox"]).json.to_string();
    assert!(!inbox.contains("couldn't start"), "{inbox}");

    std::fs::write(&f, good).unwrap();
    autopilot(&env);
    autopilot(&env);
    assert_eq!(state(&env, &a), "development");
    assert_eq!(state(&env, &b), "development");
}

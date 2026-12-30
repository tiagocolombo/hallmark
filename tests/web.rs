//! `hall web` (ADR 0052): the page, the token and host checks, and the API
//! that runs hall's own commands for it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Stdio};
use std::time::Duration;

use crate::common::{Env, commit_file};
use serde_json::{Value, json};

/// A running `hall web`, stopped when dropped.
pub struct Web {
    child: Child,
    pub port: u16,
    pub token: String,
    start: Value,
}

impl Drop for Web {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(env: &Env) -> Web {
    start_with(env, &[])
}

/// Starts `hall web` with more variables in its own environment.
fn start_with(env: &Env, vars: &[(&str, &str)]) -> Web {
    start_in(env, &env.repo, vars)
}

/// [`start_with`], from a directory that need not be a repository.
pub fn start_in(env: &Env, dir: &std::path::Path, vars: &[(&str, &str)]) -> Web {
    let mut cmd = env.std_cmd(dir);
    for (k, v) in vars {
        cmd.env(k, v);
    }
    let mut child = cmd
        .args(["web", "--port", "0", "--no-open"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let start: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}"));
    let url = start["url"].as_str().unwrap().to_string();
    let token = url.split("#token=").nth(1).unwrap().to_string();
    Web {
        child,
        port: start["port"].as_u64().unwrap() as u16,
        token,
        start,
    }
}

/// One HTTP/1.1 request; (status, body).
pub fn http(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        req.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
    }
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    s.write_all(req.as_bytes()).unwrap();
    // A large body comes chunked, and a chunk may end inside a character.
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    let out = String::from_utf8_lossy(&out);
    let status = out
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let body = out.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
    (status, body.to_string())
}

impl Web {
    pub fn get(&self, path: &str) -> (u16, Value) {
        let (code, body) = http(self.port, "GET", path, &[("X-Hall-Token", &self.token)], "");
        (code, serde_json::from_str(&body).unwrap_or(Value::Null))
    }

    /// `hall <args>` through the API, in `repo`: (status, {exit, reply, lines}).
    pub fn run(&self, repo: &str, args: &[&str]) -> (u16, Value) {
        let body = json!({ "repo": repo, "args": args }).to_string();
        let (code, out) = http(
            self.port,
            "POST",
            "/api/run",
            &[
                ("X-Hall-Token", &self.token),
                ("Content-Type", "application/json"),
            ],
            &body,
        );
        (code, serde_json::from_str(&out).unwrap_or(Value::Null))
    }
}

fn path(env: &Env) -> String {
    crate::common::p(&env.repo)
}

#[test]
fn it_prints_where_it_listens_and_serves_the_page() {
    let env = Env::initialized();
    let web = start(&env);
    assert_eq!(web.token.len(), 32);
    assert!(
        web.start["url"]
            .as_str()
            .unwrap()
            .starts_with(&format!("http://127.0.0.1:{}/#token=", web.port))
    );
    let repos = web.start["repos"].as_array().unwrap();
    assert!(repos.iter().any(|r| r["path"] == path(&env)), "{repos:?}");

    let (code, html) = http(web.port, "GET", "/", &[], "");
    assert_eq!(code, 200);
    assert!(html.contains("<title>Hallmark</title>"));
    for asset in ["/app.js", "/settings.js", "/app.css", "/icon.svg"] {
        assert_eq!(http(web.port, "GET", asset, &[], "").0, 200, "{asset}");
    }
    assert_eq!(http(web.port, "GET", "/nothing", &[], "").0, 404);
    let (code, ping) = http(web.port, "GET", "/api/ping", &[], "");
    assert_eq!(code, 200);
    assert!(ping.contains("\"ok\":true"));
}

#[test]
fn the_api_needs_the_token_and_this_address() {
    let env = Env::initialized();
    let web = start(&env);
    let (code, body) = http(web.port, "GET", "/api/repos", &[], "");
    assert_eq!(code, 401);
    assert!(body.contains("\"code\":\"USAGE\""), "{body}");
    let wrong = "0".repeat(32);
    assert_eq!(
        http(
            web.port,
            "GET",
            "/api/repos",
            &[("X-Hall-Token", &wrong)],
            ""
        )
        .0,
        401
    );
    // A page that rebinds its own name to 127.0.0.1 still sends its own Host.
    let (code, _) = http(
        web.port,
        "GET",
        "/api/repos",
        &[("Host", "evil.example:80"), ("X-Hall-Token", &web.token)],
        "",
    );
    assert_eq!(code, 403);
    assert_eq!(
        http(web.port, "GET", "/", &[("Host", "evil.example")], "").0,
        403
    );

    let (code, repos) = web.get("/api/repos");
    assert_eq!(code, 200);
    assert_eq!(repos["here"], 0);
    assert_eq!(repos["repos"][0]["path"], path(&env));
}

#[test]
fn it_runs_hall_commands_in_a_repo_as_you() {
    let env = Env::initialized();
    let (id, _) = env.new_item("Retry webhooks");
    let web = start(&env);
    let (code, r) = web.run(&path(&env), &["status"]);
    assert_eq!(code, 200, "{r}");
    assert_eq!(r["exit"], 0);
    assert_eq!(r["reply"]["items"][0]["id"], id.as_str());
    assert!(r["reply"]["next"].is_array());

    let (_, r) = web.run(&path(&env), &["drop", &id, "--reason", "from the web"]);
    assert_eq!(r["exit"], 0, "{r}");
    let dropped = env
        .journal(&id)
        .into_iter()
        .find(|e| e["event"] == "dropped")
        .expect("a dropped event");
    assert_eq!(dropped["reason"], "from the web");
    assert_ne!(dropped["actor"], "agent");

    // A command's own error is its reply, with its exit code.
    let (code, r) = web.run(&path(&env), &["status", "H-0999"]);
    assert_eq!(code, 200);
    assert_eq!(r["exit"], 3);
    assert_eq!(r["reply"]["error"]["code"], "ITEM_NOT_FOUND");
}

/// An item adopted in the main checkout makes a bare `hall status` there
/// mean that item; the page still lists every open one.
#[test]
fn the_page_lists_every_open_item_when_the_main_checkout_is_one() {
    let env = Env::initialized();
    let (other, _) = env.new_item("Retry webhooks");
    let (dropped, _) = env.new_item("Not this one");
    let r = env.hall(&env.repo, &["drop", &dropped, "--reason", "not needed"]);
    assert_eq!(r.code, 0, "{}", r.stdout);

    let web = start(&env);
    let listed = || {
        let (code, r) = web.run(&path(&env), &["status", "--open"]);
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["exit"], 0, "{r}");
        let mut ids: Vec<String> = r["reply"]["items"]
            .as_array()
            .unwrap_or_else(|| panic!("no items list: {r}"))
            .iter()
            .map(|i| i["id"].as_str().unwrap().to_string())
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(listed(), std::slice::from_ref(&other));

    crate::common::git(&env.repo, &["checkout", "-q", "-b", "side"]);
    let r = env.hall(&env.repo, &["adopt", "--title", "Adopted here"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let here = r.json["id"].as_str().unwrap().to_string();
    let mut both = vec![other, here.clone()];
    both.sort();
    assert_eq!(listed(), both);

    // Without the flag, `hall status` there is still its item.
    let r = env.hall(&env.repo, &["status"]);
    assert_eq!(r.json["id"], here.as_str());
    assert!(r.json.get("items").is_none(), "{}", r.stdout);

    // The page has no JS harness: pin the call that fills the rail, the
    // floor and the counts.
    let js = include_str!("../src/web/assets/app.js");
    assert!(js.contains("hall(['status', '--open'])"));
    assert!(!js.contains("hall(['status'])"));
}

#[test]
fn page_actions_are_yours_whatever_session_started_the_server() {
    let env = Env::initialized();
    let (id, _) = env.new_item("Retry webhooks");
    let web = start_with(
        &env,
        &[
            ("CLAUDECODE", "1"),
            ("HALL_ACTOR", "fixer"),
            ("HALL_HEADLESS", "1"),
        ],
    );
    let (_, r) = web.run(&path(&env), &["config", "set", "budget.daily", "4M"]);
    assert_eq!(r["exit"], 0, "{r}");
    let (_, r) = web.run(&path(&env), &["drop", &id, "--reason", "from the web"]);
    assert_eq!(r["exit"], 0, "{r}");
    let dropped = env
        .journal(&id)
        .into_iter()
        .find(|e| e["event"] == "dropped")
        .expect("a dropped event");
    assert_eq!(dropped["actor"], "you");
}

#[test]
fn a_setting_saved_from_the_page_is_just_its_value() {
    let env = Env::initialized();
    let web = start(&env);
    // The page's Save sends `config set <key> -- <value>`.
    let (_, r) = web.run(
        &path(&env),
        &["config", "set", "budget.per_item", "--", "800k"],
    );
    assert_eq!(r["exit"], 0, "{r}");
    assert_eq!(r["reply"]["entries"][0]["value"], "800k");
    let (_, r) = web.run(&path(&env), &["config", "set", "gates", "--", "cargo test"]);
    assert_eq!(r["exit"], 0, "{r}");
    assert_eq!(r["reply"]["entries"][0]["value"], json!(["cargo test"]));
}

#[test]
fn a_runs_steps_come_back_as_lines_before_the_reply() {
    let env = Env::initialized();
    let (id, _) = env.new_item("Traced");
    crate::common::make_spike_dir(&env);
    let runs = env.repo.join(".git/hallmark/items").join(&id).join("runs");
    std::fs::create_dir_all(&runs).unwrap();
    let end = hallmark::trace::RunEnd {
        kind: "hall_run_end".into(),
        t: jiff::Timestamp::now(),
        duration_ms: 4_000,
        exit_code: Some(0),
        failure: None,
    }
    .line();
    std::fs::write(
        runs.join("20261012T215146-fixer.jsonl"),
        format!("{}{end}", crate::common::fixture("claude/stream.jsonl")),
    )
    .unwrap();
    let web = start(&env);
    let (_, r) = web.run(&path(&env), &["trace", &id, "--list"]);
    assert_eq!(r["exit"], 0, "{r}");
    assert_eq!(r["reply"]["runs"][0]["role"], "fixer");
    let (_, r) = web.run(&path(&env), &["trace", &id, "--run", "1"]);
    assert_eq!(r["exit"], 0, "{r}");
    let lines = r["lines"].as_array().unwrap();
    assert!(!lines.is_empty());
    assert!(lines.iter().all(|s| s["kind"].is_string()), "{lines:?}");
    assert_eq!(r["reply"]["run"]["n"], 1);
}

#[test]
fn it_refuses_what_a_person_does_not_run_from_a_page() {
    let env = Env::initialized();
    let (id, _) = env.new_item("Guarded");
    let web = start(&env);
    for args in [
        vec!["hook", "stop"],
        vec!["verdict", id.as_str(), "--file", "-"],
        vec!["next", "--role", "fixer"],
        vec!["fixed", "F1"],
        vec!["watch", id.as_str()],
        vec!["trace", id.as_str(), "--follow"],
        vec!["new", "x", "--open"],
        vec!["adopt"],
        vec!["setup"],
        vec!["init"],
        vec!["web"],
        vec!["daemon", "run", "--once"],
        vec!["update", "--source", "https://example.com/other.git"],
        vec!["propose-ready", "--summary", "done"],
    ] {
        let (code, r) = web.run(&path(&env), &args);
        assert_eq!(code, 400, "{args:?}: {r}");
        assert_eq!(r["error"]["code"], "USAGE", "{args:?}: {r}");
    }
    // Only a repo the app shows.
    let elsewhere = env.root.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let (code, r) = web.run(&crate::common::p(&elsewhere), &["status"]);
    assert_eq!(code, 400);
    assert_eq!(r["error"]["code"], "NOT_A_REPO");
    let (code, r) = web.run(&path(&env), &["no-such-command"]);
    assert_eq!(code, 400);
    assert_eq!(r["error"]["code"], "USAGE");
}

#[test]
fn the_diff_is_the_items_branch_against_its_base() {
    let env = Env::initialized();
    let (id, wt) = env.new_item("Diffed");
    commit_file(&wt, "webhook.txt", "retry 6 times\n");
    let web = start(&env);
    let repo = path(&env)
        .replace('/', "%2F")
        .replace(':', "%3A")
        .replace('\\', "%5C");
    let (code, d) = web.get(&format!("/api/diff?repo={repo}&id={id}"));
    assert_eq!(code, 200, "{d}");
    assert_eq!(d["range"], format!("main...hm/{}-diffed", id).as_str());
    let lines: Vec<&str> = d["lines"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(lines.contains(&"+retry 6 times"), "{lines:?}");
}

/// An origin whose `main` is one commit (`theirs.txt`) ahead of the local one.
fn origin_ahead(env: &Env) {
    let behind = crate::common::git(&env.repo, &["rev-parse", "HEAD"]);
    let origin = crate::common::p(&env.root.join("origin.git"));
    crate::common::git(&env.root, &["init", "-q", "--bare", "-b", "main", &origin]);
    crate::common::git(&env.repo, &["remote", "add", "origin", &origin]);
    commit_file(&env.repo, "theirs.txt", "someone else's work\n");
    crate::common::git(&env.repo, &["push", "-q", "origin", "main"]);
    crate::common::git(&env.repo, &["reset", "-q", "--hard", behind.trim()]);
}

/// The `/api/diff` reply for an item.
fn diff_of(env: &Env, id: &str) -> Value {
    let web = start(env);
    let repo = path(env)
        .replace('/', "%2F")
        .replace(':', "%3A")
        .replace('\\', "%5C");
    let (code, d) = web.get(&format!("/api/diff?repo={repo}&id={id}"));
    assert_eq!(code, 200, "{d}");
    d
}

#[test]
fn a_backlog_item_has_an_empty_diff() {
    let env = Env::initialized();
    let r = env.hall(&env.repo, &["new", "--title", "Later", "--backlog"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    // With the main checkout on another branch, `main...` would show its work.
    crate::common::git(&env.repo, &["switch", "-q", "-c", "other"]);
    commit_file(&env.repo, "other.txt", "not the item's\n");
    let d = diff_of(&env, r.json["id"].as_str().unwrap());
    assert_eq!(d["lines"], serde_json::json!([]), "{d}");
    assert_eq!(d["range"], "main");
}

#[test]
fn the_diff_leaves_out_what_others_merged_while_the_local_base_is_behind() {
    let env = Env::initialized();
    origin_ahead(&env);
    // The item starts from origin/main, one commit ahead of the local main.
    let (id, wt) = env.new_item("Diffed");
    commit_file(&wt, "webhook.txt", "retry 6 times\n");
    let d = diff_of(&env, &id);
    assert_eq!(d["range"], format!("origin/main...hm/{id}-diffed").as_str());
    let text = d["lines"].to_string();
    assert!(text.contains("+retry 6 times"), "{text}");
    assert!(!text.contains("theirs.txt"), "{text}");
}

/// Lands the item on origin's `main` with `how`, leaving the local one behind,
/// and returns its diff.
fn landed_diff(how: &str) -> String {
    let env = Env::initialized();
    origin_ahead(&env);
    let (id, wt) = env.new_item("Landed");
    commit_file(&wt, "webhook.txt", "retry 6 times\n");
    let behind = crate::common::git(&env.repo, &["rev-parse", "main"]);
    crate::common::git(&env.repo, &["merge", "-q", "--ff-only", "origin/main"]);
    let branch = format!("hm/{id}-landed");
    crate::common::git(&env.repo, &["merge", "-q", "--no-edit", how, &branch]);
    crate::common::git(&env.repo, &["push", "-q", "origin", "main"]);
    crate::common::git(&env.repo, &["reset", "-q", "--hard", behind.trim()]);
    diff_of(&env, &id)["lines"].to_string()
}

#[test]
fn an_item_merged_into_origin_still_shows_its_changes() {
    let text = landed_diff("--no-ff");
    assert!(text.contains("+retry 6 times"), "{text}");
    assert!(!text.contains("theirs.txt"), "{text}");
}

#[test]
fn an_item_fast_forwarded_into_origin_still_shows_its_changes() {
    let text = landed_diff("--ff-only");
    assert!(text.contains("+retry 6 times"), "{text}");
    assert!(!text.contains("theirs.txt"), "{text}");
}

/// Commits `name` on origin's `main`, leaving the local one where it was.
fn origin_moves(env: &Env, name: &str) {
    let behind = crate::common::git(&env.repo, &["rev-parse", "main"]);
    crate::common::git(&env.repo, &["merge", "-q", "--ff-only", "origin/main"]);
    commit_file(&env.repo, name, "someone else's work\n");
    crate::common::git(&env.repo, &["push", "-q", "origin", "main"]);
    crate::common::git(&env.repo, &["reset", "-q", "--hard", &behind]);
}

/// Merges `branch` into origin's `main` with `how`, leaving the local one where
/// it was.
fn land(env: &Env, how: &str, branch: &str) {
    let behind = crate::common::git(&env.repo, &["rev-parse", "main"]);
    crate::common::git(&env.repo, &["merge", "-q", "--ff-only", "origin/main"]);
    crate::common::git(&env.repo, &["merge", "-q", "--no-edit", how, branch]);
    crate::common::git(&env.repo, &["push", "-q", "origin", "main"]);
    crate::common::git(&env.repo, &["reset", "-q", "--hard", &behind]);
}

/// Without a reflog (the sweeper deletes it with the branch), only the merge
/// commit says where the item landed: the first one, not a later one.
#[test]
fn a_merged_items_diff_needs_no_reflog_and_ignores_later_merges() {
    let env = Env::initialized();
    origin_ahead(&env);
    let (id, wt) = env.new_item("Landed");
    commit_file(&wt, "webhook.txt", "retry 6 times\n");
    let branch = format!("hm/{id}-landed");
    land(&env, "--no-ff", &branch);
    crate::common::git(&env.repo, &["branch", "later", "origin/main"]);
    crate::common::git(&env.repo, &["switch", "-q", "later"]);
    commit_file(&env.repo, "later.txt", "merged after the item\n");
    crate::common::git(&env.repo, &["switch", "-q", "main"]);
    land(&env, "--no-ff", "later");
    let full = format!("refs/heads/{branch}");
    crate::common::git(&env.repo, &["reflog", "expire", "--expire=all", &full]);
    assert_eq!(
        crate::common::git(&env.repo, &["reflog", "show", &full]),
        ""
    );
    let text = diff_of(&env, &id)["lines"].to_string();
    assert!(text.contains("+retry 6 times"), "{text}");
    assert!(!text.contains("theirs.txt"), "{text}");
    assert!(!text.contains("later.txt"), "{text}");
}

/// Rebases the item with `how` onto a newer origin `main`, then fast-forwards
/// origin to it, and returns its diff.
fn rebased_diff(how: &[&str]) -> String {
    let env = Env::initialized();
    origin_ahead(&env);
    let (id, wt) = env.new_item("Landed");
    commit_file(&wt, "webhook.txt", "retry 6 times\n");
    origin_moves(&env, "newer.txt");
    crate::common::git(&wt, how);
    land(&env, "--ff-only", &format!("hm/{id}-landed"));
    diff_of(&env, &id)["lines"].to_string()
}

#[test]
fn a_rebased_items_diff_starts_where_it_was_rebased_to() {
    for how in [
        &["rebase", "-q", "origin/main"][..],
        &["pull", "-q", "--rebase", "origin", "main"][..],
    ] {
        let text = rebased_diff(how);
        assert!(text.contains("+retry 6 times"), "{how:?}: {text}");
        assert!(!text.contains("newer.txt"), "{how:?}: {text}");
    }
}

#[test]
fn a_branch_reset_to_a_newer_base_has_no_changes_of_its_own() {
    let env = Env::initialized();
    origin_ahead(&env);
    let (id, wt) = env.new_item("Restarted");
    commit_file(&wt, "webhook.txt", "retry 6 times\n");
    origin_moves(&env, "newer.txt");
    crate::common::git(&wt, &["reset", "-q", "--hard", "origin/main"]);
    assert_eq!(diff_of(&env, &id)["lines"], serde_json::json!([]));
}

/// Dropping a commit of the item's own is not starting over.
#[test]
fn a_reset_that_drops_the_last_commit_keeps_the_earlier_ones() {
    let env = Env::initialized();
    origin_ahead(&env);
    let (id, wt) = env.new_item("Trimmed");
    commit_file(&wt, "webhook.txt", "retry 6 times\n");
    commit_file(&wt, "dropped.txt", "not wanted\n");
    crate::common::git(&wt, &["reset", "-q", "--hard", "HEAD~1"]);
    land(&env, "--ff-only", &format!("hm/{id}-trimmed"));
    let text = diff_of(&env, &id)["lines"].to_string();
    assert!(text.contains("+retry 6 times"), "{text}");
    assert!(!text.contains("theirs.txt"), "{text}");
}

#[test]
fn a_new_item_with_no_commits_shows_no_changes() {
    let env = Env::initialized();
    origin_ahead(&env);
    let (id, _) = env.new_item("Empty");
    assert_eq!(diff_of(&env, &id)["lines"], serde_json::json!([]));
}

#[test]
fn unpushed_commits_on_the_local_base_are_not_the_items() {
    let env = Env::initialized();
    let origin = crate::common::p(&env.root.join("origin.git"));
    crate::common::git(&env.root, &["init", "-q", "--bare", "-b", "main", &origin]);
    crate::common::git(&env.repo, &["remote", "add", "origin", &origin]);
    crate::common::git(&env.repo, &["push", "-q", "origin", "main"]);
    commit_file(&env.repo, "unpushed.txt", "not on origin yet\n");
    let (id, wt) = env.new_item("Local");
    // Start the item from the local main, as adopting such a branch would.
    crate::common::git(&wt, &["reset", "-q", "--hard", "main"]);
    commit_file(&wt, "webhook.txt", "retry 6 times\n");
    let d = diff_of(&env, &id);
    assert_eq!(d["range"], format!("main...hm/{id}-local").as_str());
    let text = d["lines"].to_string();
    assert!(text.contains("+retry 6 times"), "{text}");
    assert!(!text.contains("unpushed.txt"), "{text}");
}

/// No JS harness: pin that the timer leaves an open diff alone, since a
/// redraw loses the reader's scroll position.
#[test]
fn an_open_diff_is_not_redrawn_by_the_timer() {
    let js = include_str!("../src/web/assets/app.js");
    assert!(js.contains("(tab === 'gazette' || tab === 'diff')) return refreshShell();"));
}

/// Pinned the same way: a refresh changes the page, the rail and the feed in
/// place. Setting innerHTML would throw away every scroll position in them.
#[test]
fn a_refresh_changes_the_page_in_place() {
    let js = include_str!("../src/web/assets/app.js");
    for needle in [
        "if (S.hash === location.hash) patch($('#main'), html, !auto);",
        "patch($('#rail'),",
        "patch($('#feed'),",
        "if (fb) patch(fb, floorBody());",
        "patch(c, cardsHtml());",
        "draw(true);",
    ] {
        assert!(js.contains(needle), "app.js lost `{needle}`");
    }
    for gone in ["$('#rail').innerHTML", "$('#feed').innerHTML"] {
        assert!(!js.contains(gone), "app.js redraws with `{gone}`");
    }
}

/// The lines of the patch algorithm that carry the behaviour, and the keys
/// that let lists move entries instead of rewriting them.
#[test]
fn the_patch_keeps_what_the_reader_has_changed() {
    let js = include_str!("../src/web/assets/app.js");
    for needle in [
        // keyed reuse, so a reordered list moves its rows
        "const was = k ? old.get(k) :",
        "if (wanted.has(k) && !old.has(k)) old.set(k, n); else n.remove();",
        // typed text stays on an automatic refresh
        "if (!reset) return;",
        // an open <details> stays open
        "const theirs = (a) => a === 'open' && was.nodeName === 'DETAILS';",
        "!theirs(name)",
        // text, attributes and children are changed, not replaced
        "was.nodeValue = n.nodeValue",
        "was.setAttribute(name, value)",
        "patchChildren(was, n, reset);",
        // keys on the lists
        "class=\"kcard${cardTone}\" data-key=",
        "class=\"icard${cardTone}\" data-key=",
        "data-key=\"${esc(i.id)}\" href=\"#/item/${esc(i.id)}\" title=",
        "class=\"frow ${f.tone}\" data-key=",
        // a different question gets a fresh answer form
        "data-form=\"answer\" data-key=\"answer-${esc(x.qid)}\"",
    ] {
        assert!(js.contains(needle), "app.js lost `{needle}`");
    }
    assert!(
        !js.contains("el.innerHTML = html"),
        "patch rewrites with innerHTML"
    );
}

/// The floor's loop card counts this repo's items, so its caption is about
/// them too, not every worker the daemon has in every repo.
#[test]
fn the_loop_card_says_where_its_items_are() {
    let js = include_str!("../src/web/assets/app.js");
    assert!(js.contains("esc(stages || 'nothing running')"));
    assert!(!js.contains("esc(d.hud.daemon"));
}

/// The Usage tab says what planning cost under the table, or nothing.
#[test]
fn an_items_usage_tab_says_what_planning_cost() {
    let js = include_str!("../src/web/assets/app.js");
    assert!(js.contains("const planning = r.reply.planning_usd;"));
    assert!(js.contains(
        "+ (planning ? `<p class=\"small muted\">Planning it cost ${usd(planning)} more, booked \
         to the Front Desk.</p>` : '');"
    ));
}

#[test]
fn a_swept_items_diff_reads_the_ref_its_branch_moved_to() {
    let env = Env::initialized();
    let (id, wt) = env.new_item("Diffed");
    commit_file(&wt, "webhook.txt", "retry 6 times\n");
    let r = env.hall(&env.repo, &["drop", &id, "--reason", "not needed"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    // `sweep_branches` moves the dropped item's branch (ADR 0091). It never
    // went to review, so it has no frozen commit to fall back on.
    let r = env.hall(&env.repo, &["config", "set", "sweep_branches", "true"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let r = env.hall(&env.repo, &["daemon", "run", "--once", "--only", "sweeper"]);
    assert_eq!(r.json["steps"][0]["progress"], "worked", "{}", r.stdout);
    let web = start(&env);
    let repo = path(&env)
        .replace('/', "%2F")
        .replace(':', "%3A")
        .replace('\\', "%5C");
    let (code, d) = web.get(&format!("/api/diff?repo={repo}&id={id}"));
    assert_eq!(code, 200, "{d}");
    assert_eq!(
        d["range"],
        format!("main...refs/hallmark/items/{id}").as_str()
    );
    let lines: Vec<&str> = d["lines"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(lines.contains(&"+retry 6 times"), "{lines:?}");
}

#[test]
fn a_taken_port_is_an_error_when_you_asked_for_it() {
    let env = Env::initialized();
    let web = start(&env);
    let port = web.port.to_string();
    let r = env.hall(&env.repo, &["web", "--port", &port, "--no-open"]);
    assert_eq!(r.code, 2, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "USAGE");
}

#[cfg(unix)]
#[test]
fn a_restart_comes_back_on_the_same_port_and_token() {
    let env = Env::initialized();
    let web = start(&env);
    let (code, _) = http(
        web.port,
        "POST",
        "/api/restart",
        &[("X-Hall-Token", &web.token)],
        "{}",
    );
    assert_eq!(code, 200);
    let mut back = false;
    for _ in 0..50 {
        hallmark::daemon::nap(Duration::from_millis(200));
        if TcpStream::connect(("127.0.0.1", web.port)).is_ok() {
            let (code, _) = web.get("/api/repos");
            if code == 200 {
                back = true;
                break;
            }
        }
    }
    assert!(back, "hall web didn't come back on port {}", web.port);
}

#[test]
fn its_start_line_and_reply_have_schemas() {
    let env = Env::new();
    for name in ["web", "web-line"] {
        let r = env.hall(&env.repo, &["schema", name]);
        assert_eq!(r.code, 0, "{name}: {}", r.stdout);
    }
}

/// The page has no JS harness: pin the Kanban board's stage mapping and its
/// remembered switch in the shipped script.
/// The server runs `plan prioritize`, `plan apply` and `plan again` alone,
/// so any other `plan` command gets no button.
#[test]
fn the_page_offers_no_button_for_a_plan_command_the_server_refuses() {
    let js = include_str!("../src/web/assets/app.js");
    assert!(js.contains(
        "if (a[1] === 'plan' && !['prioritize', 'apply', 'again'].includes(a[2])) return false;"
    ));
    let args = |s: &str| s.split(' ').map(String::from).collect::<Vec<String>>();
    assert!(hallmark::cli::allowed_on_web(&args("plan apply P-0001")).is_ok());
    assert!(hallmark::cli::allowed_on_web(&args("plan again P-0001")).is_ok());
    assert!(hallmark::cli::allowed_on_web(&args("plan P-0001")).is_err());
    assert!(hallmark::cli::allowed_on_web(&args("plan --open")).is_err());
}

#[test]
fn the_kanban_board_maps_states_to_stages() {
    let js = include_str!("../src/web/assets/app.js");
    for needle in [
        "['Backlog', 'Front desk · by priority', 'var(--clerk)', (i) => i.state === 'backlog']",
        // The column keeps the order `hall status` gives, not the filter's.
        "name === 'Backlog' ? S.data.items.filter((i) => keep(i) && all.includes(i)) : all.filter(keep)",
        "i.state === 'development' || i.state === 'awaiting_you'",
        "i.state === 'fixing' || i.state === 'escalated'",
        "i.state === 'closed' && i.watched",
        "i.delivered === 'merged' && mergedToday(i)",
        "save('hall-floorView'",
        "load('hall-floorView')",
    ] {
        assert!(js.contains(needle), "app.js lost `{needle}`");
    }
    // Only the Delivery office's watched PRs count as shipped and open.
    assert!(!js.contains("i.state === 'closed' && !i.delivered"));
}

/// The page reads an item's story from its journal: every request and
/// criterion it shows comes from these two events.
#[test]
fn an_items_story_is_in_its_journal_and_on_its_page() {
    let env = Env::initialized();
    let script = env.script(serde_json::json!([
        {"role": "pm", "structured": {"title": "Retry webhooks", "criteria": ["Stops after 6"],
            "priority": "now", "duplicate_of": "", "reason": "broken"}},
        {"role": "intake", "structured": {"decision": "new", "target": "", "parallel": false,
            "reason": "alone", "parts": [], "paths": ["a.rs"], "estimate_lines": 90}},
    ]));
    let r = env.hall_fake(&env.repo, &script, &["new", "Retry them", "--backlog"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    // What the Lead writes when it folds another request in (ADR 0068).
    let journal = env.repo.join(".git/hallmark/items/H-0001/events.jsonl");
    let added = serde_json::json!({
        "v": 1, "t": jiff::Timestamp::now().to_string(), "actor": "you", "item": "H-0001",
        "event": "scope_added", "request": "Log each retry", "criteria": ["Each retry is logged"]
    });
    let mut text = std::fs::read_to_string(&journal).unwrap();
    text.push_str(&format!("{added}\n"));
    std::fs::write(&journal, text).unwrap();
    let log = env.hall(
        &env.repo,
        &[
            "log",
            "H-0001",
            "--kind",
            "created",
            "--kind",
            "scope_added",
        ],
    );
    let events = log.json["events"].as_array().unwrap();
    assert_eq!(events.len(), 2, "{}", log.stdout);
    assert_eq!(events[0]["request"], "Retry them");
    assert_eq!(events[0]["criteria"], serde_json::json!(["Stops after 6"]));
    assert_eq!(events[1]["event"], "scope_added");
    assert_eq!(events[1]["request"], "Log each retry");
    assert_eq!(
        events[1]["criteria"],
        serde_json::json!(["Each retry is logged"])
    );

    let js = include_str!("../src/web/assets/app.js");
    for needle in [
        "['log', id, '--kind', 'created', '--kind', 'scope_added']",
        // A backlog item opens on it.
        "asked || (i.state === 'backlog' ? 'story' : 'journal')",
        "`hall plan prioritize ${id} ${p}`",
        "await ({ story, journal,",
        // The request, the added scope and every criterion.
        "const requests = events.filter((e) => e.request)",
        "e.event === 'scope_added' ? 'Added scope' : 'Request'",
        "<h2>${h}</h2><div class=\"prose\">${esc(text)}</div>",
        "events.flatMap((e) => e.criteria || [])",
        "<h2>Acceptance criteria</h2>",
        "criteria.map((c) => `<li>${esc(c)}</li>`)",
        "'<div class=\"empty\">None were written.</div>'",
        "'<div class=\"empty\">No request was written down for this item.</div>'",
        // The estimate and what it waits for, or none.
        "const none = '<span class=\"muted\">none</span>';",
        "<dt>Estimate</dt><dd>${i.estimate_lines ? `about ${esc(i.estimate_lines)} lines` : none}</dd>",
        "<dt>Waits for</dt><dd>${after.join('<br>') || none}</dd>",
    ] {
        assert!(js.contains(needle), "app.js lost `{needle}`");
    }
}

/// An item's page shows each dependency's own state, whatever state the item
/// is in: a dropped one must not read as finished.
#[test]
fn an_items_page_shows_each_dependencys_state() {
    let env = Env::initialized();
    let run = |args: &[&str]| {
        let r = env.hall(&env.repo, args);
        assert_eq!(r.code, 0, "{args:?}: {}", r.stdout);
        r
    };
    run(&["new", "--title", "First", "--backlog"]);
    run(&["new", "--title", "Second", "--backlog", "--after", "H-0001"]);
    run(&["drop", "H-0001", "--reason", "not wanted"]);
    run(&["start", "H-0002", "--force"]);
    // What the page reads: the started item still names what it was after,
    // and that item's state is in the full list.
    let list = run(&["status", "--all"]);
    let items = list.json["items"].as_array().unwrap();
    let item = |id: &str| items.iter().find(|i| i["id"] == id).unwrap();
    assert_eq!(item("H-0001")["state"], "dropped", "{}", list.stdout);
    assert_eq!(item("H-0002")["state"], "development", "{}", list.stdout);
    assert_eq!(item("H-0002")["after"], serde_json::json!(["H-0001"]));

    let js = include_str!("../src/web/assets/app.js");
    for needle in [
        "await hall(['status', '--all'])",
        "const d = others.find((o) => o.id === x);",
        "d ? ` ${pill(d.state)}",
        "d.delivered ?",
    ] {
        assert!(js.contains(needle), "app.js lost `{needle}`");
    }
    // Not waited for is not the same as finished.
    assert!(!js.contains(">finished<"));
}

/// ADR 0084: the item's page offers Accept while a merged item isn't
/// accepted, and shows that it was.
#[test]
fn the_page_may_run_accept() {
    let env = Env::initialized();
    let (id, _) = env.new_item("Retry webhooks");
    let web = start(&env);
    // The page may run it: here the command refuses, not the server.
    let (_, r) = web.run(&path(&env), &["accept", &id]);
    assert_eq!(r["reply"]["error"]["code"], "WRONG_STATE", "{r}");

    let js = include_str!("../src/web/assets/app.js");
    for needle in [
        "'plan', 'accept', 'engines']",
        "if (i.delivered === 'merged' && !i.accepted) extra.push({ command: `hall accept ${id}`, does: 'accept' });",
        "${i.accepted ? `<span>accepted${i.accepted.note ? `: “${esc(i.accepted.note)}”` : ''}</span>` : ''}",
    ] {
        assert!(js.contains(needle), "app.js lost `{needle}`");
    }
}

#[test]
fn web_announces_each_new_fallback_once_and_ignores_stale_refreshes() {
    let js = include_str!("../src/web/assets/app.js");
    let section = |a: &str, b: &str| js.split_once(a).unwrap().1.split_once(b).unwrap().0;
    let script = format!(
        "async function refreshShell(){}\nconst fallbackLine{}\n{}",
        section("async function refreshShell()", "const sidebar ="),
        section("const fallbackLine", "function feed()"),
        r#"
const assert = require('node:assert/strict');
const S={token:true,repo:'a',shellSeq:0,ticks:1,daemon:{}};
const alerts=[], toast=t=>alerts.push(t), drawShell=()=>{}, errorOf=()=>null;
const pending=[];
function hall([cmd]) {
  if(cmd!=='hud') return Promise.resolve({reply:{}});
  return new Promise(resolve=>pending.push(live=>resolve({reply:{live}})));
}
(async()=>{
  const lines=['Engine changed','Model changed','Primary restored','Engine available','Engines exhausted']
      .map(x=>'2026-01-01T00:00:00Z '+x+': H-0001 builder');
  const seed=refreshShell(); pending.shift()([lines[0]]); await seed;
  assert.equal(alerts.length,0);
  const old=refreshShell(), newer=refreshShell();
  pending.pop()(lines); await newer;
  pending.shift()([]); await old;
  showFallbacks('a',lines); showFallbacks('b',lines);
  assert.deepEqual(alerts,lines.slice(1).map(s=>s.slice(21)));
  for(const l of lines) assert.equal(feedLine(l).tone,'warn');
})().catch(e=>{console.error(e);process.exitCode=1});
"#
    );
    let result = std::process::Command::new("node")
        .args(["-e", &script])
        .output();
    if let Err(e) = &result
        && e.kind() == std::io::ErrorKind::NotFound
    {
        return;
    }
    let output = result.unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn floor_shows_active_models_for_each_role_and_lane() {
    let env = Env::initialized();
    let web = start(&env);
    let (code, run) = web.run(&path(&env), &["hud", "--lines", "10"]);
    assert_eq!(code, 200);
    let roles = run["reply"]["roles"].as_array().unwrap();
    let names: Vec<&str> = roles.iter().map(|r| r["role"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        vec!["intake", "builder", "reviewer", "fixer", "librarian"]
    );
    let lanes: Vec<&str> = roles.iter().map(|r| r["lane"].as_str().unwrap()).collect();
    assert_eq!(
        lanes,
        vec!["Backlog", "Development", "Review", "Fixing", "Library"]
    );

    let js = include_str!("../src/web/assets/app.js");
    for call in [
        "${roleModelsHtml()}",
        "${laneModelBadge(name)}</header>",
        "${laneModelBadge(k)}</div>",
    ] {
        assert!(js.contains(call), "the Floor no longer calls {call}");
    }
    let section = |a: &str, b: &str| js.split_once(a).unwrap().1.split_once(b).unwrap().0;
    let script = format!(
        "const ROLE_COLOR{}\n{}",
        section("const ROLE_COLOR", "async function floor()"),
        r#"
const assert = require('node:assert/strict');
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const clock = () => '17:41';
const S = {
  data: {
    hud: {
      roles: [
        { role: 'intake', lane: 'Backlog', engine: 'claude', model: 'sonnet', status: 'primary' },
        { role: 'builder', lane: 'Development', engine: 'claude', model: 'opus', status: 'primary', active: 1 },
        { role: 'reviewer', lane: 'Review', engine: 'antigravity', model: 'gemini-4-neon-high', primary: 'claude:opus', status: 'fallback', until: '2026-12-28T22:41:00Z' },
        { role: 'fixer', lane: 'Fixing', engine: 'claude', model: 'sonnet', status: 'exhausted', until: '2026-12-28T22:41:00Z' },
        { role: 'librarian', lane: 'Library', engine: 'claude', model: 'haiku', status: 'primary' },
      ],
    },
  },
};
const bar = roleModelsHtml();
assert(bar.includes('Models by role'));
assert(bar.includes('claude:sonnet'));
assert(bar.includes('antigravity:gemini-4-neon-high'));
assert(bar.includes('model-chip warn'));
assert(bar.includes('model-chip stop'));
assert(bar.includes('1 running'));
const revLane = laneModelBadge('Review');
assert(revLane.includes('antigravity:gemini-4-neon-high') && revLane.includes('warn') && revLane.includes('fallback'));
const fixLane = laneModelBadge('Fixing');
assert(fixLane.includes('claude:sonnet') && fixLane.includes('stop') && fixLane.includes('limited'));
const devRoom = laneModelBadge('Workshop');
assert(devRoom.includes('claude:opus') && devRoom.includes('dot ok'));
assert.equal(laneModelBadge('Checks'), '');
"#
    );
    let result = std::process::Command::new("node")
        .args(["-e", &script])
        .output();
    if let Err(e) = &result
        && e.kind() == std::io::ErrorKind::NotFound
    {
        return;
    }
    let output = result.unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Settings explains the sandbox: what it covers and doesn't, every
/// `[sandbox]` key in plain words with hall's own default, and a warning on
/// what loosens it. `only_a_sandboxed_claude_builds_a_foundation`
/// (architect.rs) checks what it says of a new project's first item.
#[test]
fn settings_explain_the_sandbox() {
    let env = Env::initialized();
    let list = || env.hall(&env.repo, &["config", "list"]).json;
    let defaults = list();
    // As the page saves them.
    for (key, value) in [
        ("mode", "off"),
        ("allow_write", r#"["~/.cache/nix"]"#),
        ("domains", r#"["crates.io", "static.crates.io"]"#),
        ("local_binding", "false"),
    ] {
        let key = format!("sandbox.{key}");
        let r = env.hall(&env.repo, &["config", "set", &key, "--", value]);
        assert_eq!(r.code, 0, "{}", r.stdout);
    }
    let replies = env.root.join("sandbox.json");
    let text = json!({ "defaults": defaults, "changed": list() }).to_string();
    std::fs::write(&replies, text).unwrap();
    crate::welcome::run_node(&["tests/sandbox_settings.js", &crate::common::p(&replies)]);

    // The section the page links to.
    let docs = include_str!("../docs/configuration.md");
    assert!(docs.lines().any(|l| l == "## The sandbox"));
}

/// ADR 0104: every key named in the setup wizard exists in `hall config list`,
/// `hall web` exposes `engines roles`/`engines check` and `/settings.js`, and
/// settings autosave without per-setting Save buttons.
#[test]
fn setup_wizard_words_match_config_and_autosave_behaves() {
    let env = Env::initialized();
    // No real CLI is started by the check below.
    let missing = env.root.join("no-codex-here").display().to_string();
    let web = start_with(
        &env,
        &[
            ("HALL_CODEX", &missing),
            ("HALL_ANTIGRAVITY", &missing),
            ("HALL_OPENCODE", &missing),
            ("HALL_GEMINI", &missing),
        ],
    );

    // `hall config list` includes defaults, and `config get` / `engines roles` work via /api/run
    // while `engines key set` is refused from the web app (ADR 0104).
    let cfg = env.hall(&env.repo, &["config", "list"]);
    assert_eq!(cfg.code, 0, "{}", cfg.stdout);
    let entries = cfg.json["entries"].as_array().unwrap();
    let known: std::collections::BTreeSet<&str> =
        entries.iter().filter_map(|e| e["key"].as_str()).collect();
    let (code, base) = web.run(&path(&env), &["config", "get", "base"]);
    assert_eq!(code, 200, "{base}");
    assert_eq!(base["reply"]["entries"][0]["default"], "main", "{base}");
    let (code, roles) = web.run(&path(&env), &["engines", "roles"]);
    assert_eq!(code, 200, "{roles}");
    assert_eq!(roles["reply"]["roles"].as_array().unwrap().len(), 5);
    for args in [
        &["engines", "key", "set", "openai", "--value", "sk-test"][..],
        &["engines", "key", "set", "openai", "--stdin"],
        &["engines", "key", "unset", "openai"],
        &["setup", "mcp"],
        &["setup", "git-hooks"],
        &["setup", "claude", "--statusline"],
        &["setup", "codex", "--force"],
        &["setup", "gemini", "--interactive"],
    ] {
        let (code, r) = web.run(&path(&env), args);
        assert_eq!(code, 400, "{args:?}: {r}");
        assert_eq!(r["error"]["code"], "USAGE", "{args:?}: {r}");
        let msg = r["error"]["message"].as_str().unwrap_or("");
        assert!(
            msg.contains("doesn't run from the web app"),
            "{args:?}: {r}"
        );
    }
    for args in [
        &["engines"][..],
        &["engines", "list"],
        &["engines", "key", "list"],
    ] {
        let (code, r) = web.run(&path(&env), args);
        assert_eq!(code, 200, "{args:?}: {r}");
    }
    for engine in ["claude", "antigravity", "codex", "gemini", "opencode"] {
        let (code, setup) = web.run(&path(&env), &["setup", engine]);
        assert_eq!(code, 200, "{setup}");
        if engine == "claude" {
            assert!(setup["reply"]["error"]["message"].is_string(), "{setup}");
        } else {
            assert_eq!(setup["reply"]["target"], engine, "{setup}");
        }
        let (code, check) = web.run(&path(&env), &["engines", "check", engine]);
        assert_eq!(code, 200, "{check}");
        let c = &check["reply"]["checks"][0];
        assert_eq!(c["name"], engine, "{check}");
        assert_eq!(c["integration"]["ok"], engine != "claude", "{check}");
    }

    // Notifications go to the user's file until the repo has a [notify].
    assert_eq!(cfg.json["notify_file"], cfg.json["user_file"]);
    let file = env.repo.join(".hallmark.toml");
    let before = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{before}\n[notify]\n")).unwrap();
    let shared = env.hall(&env.repo, &["config", "list"]);
    assert_eq!(shared.json["notify_file"], shared.json["repo_file"]);
    std::fs::write(&file, before).unwrap();

    let js = include_str!("../src/web/assets/settings.js");
    let app = include_str!("../src/web/assets/app.js");
    let web = &app[app.find("const WEB =").unwrap()..app.find("function readToken(").unwrap()];
    let actions =
        &app[app.find("function actions(").unwrap()..app.find("const copyable =").unwrap()];
    let predicates =
        &app[app.find("function split(cmd)").unwrap()..app.find("function toast(").unwrap()];
    // No per-setting Save buttons remain.
    for removed in ["data-save=", "data-limit-save=", "data-role-save="] {
        assert!(!js.contains(removed), "settings.js still has `{removed}`");
    }

    // Run settings.js logic under node (when available) to verify WORDS/STEP_KEYS
    // against real config keys and test autosave/validation/Escape/Enter paths.
    let known_json = serde_json::to_string(&known).unwrap();
    let script = format!(
        r#"
const assert = require('node:assert/strict');
const known = new Set({known_json});
// Include leading zeros and high bytes to catch lossy topic encoding.
const crypto = {{
  getRandomValues(bytes) {{
    bytes.set([0, 1, 15, 16, 36, 127, 128, 255]);
    return bytes;
  }},
}};
const listeners = {{}};
global.document = {{
  activeElement: null,
  addEventListener: (t, fn) => {{ (listeners[t] ||= []).push(fn); }},
  querySelector: (sel) => {{
    const m = sel.match(/data-key="([^"]+)"/);
    return m ? {{ key: m[1], replaceChildren() {{}}, contains() {{ return false; }} }} : null;
  }},
  querySelectorAll: () => [],
  getElementById: (id) => domById[id] || null,
}};
global.CSS = {{ escape: (s) => s }};
const domById = {{}};
const calls = [];
let nextError = null;
global.S = {{ repo: 'r', running: 0, hash: null }};
global.esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({{'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}}[c]));
global.usd = (n) => '$' + Number(n || 0).toFixed(2);
global.ago = () => 'just now';
global.clock = () => '12:00';
global.copyable = (c) => `<code>${{c}}</code>`;
global.head = (a, b) => `${{a}}:${{b}}`;
global.failure = () => '';
global.toast = () => {{}};
{actions}
{web}
{predicates}
global.command = (a) => a.join(' ');
global.route = () => ['settings', 'limits'];
global.patch = () => {{}};
global.$ = () => ({{ contains: () => true }});
global.draw = async () => {{}};
global.errorOf = (r) => r && r.error ? r.error : null;
global.hall = async (args) => {{
  calls.push(args);
  if (nextError) {{ const e = nextError; nextError = null; return {{ error: {{ message: e }} }}; }}
  return {{ reply: {{}} }};
}};

{js}

(async () => {{
  // 1. Every key in WORDS and STEP_KEYS exists in `hall config list`.
  for (const k of Object.keys(WORDS)) assert(known.has(k), `unknown WORDS key: ${{k}}`);
  for (const sections of Object.values(STEP_KEYS)) {{
    for (const [, keys] of sections) {{
      for (const k of keys) assert(known.has(k), `unknown STEP_KEYS key: ${{k}}`);
    }}
  }}

  // 2. Amount parsing and validation.
  assert.equal(amountValue('cap', '20', 'M'), '20M');
  assert.equal(amountValue('cap', '5', '$'), '$5');
  assert.equal(amountValue('time', '30', 'm'), '30m');
  assert.equal(amountValue('time', '1.5', 'm'), null);
  assert.equal(amountValue('usd', '0', '$'), null);
  assert.equal(amountValue('cap', 'abc', 'M'), null);

  // 3. saveText: no-op when unchanged, saves on change, clears to default, keeps error on refusal.
  resetSetup('r');
  SU.entries = [
    {{ key: 'base', value: 'main', default: 'main', source: 'default', kind: 'string' }},
    {{ key: 'gates', value: ['cargo test'], default: [], source: 'repo', kind: 'list' }},
  ];
  const baseEl = {{ dataset: {{ text: 'base' }}, value: 'main', defaultValue: 'main' }};
  await saveText(baseEl);
  assert.equal(calls.length, 0);

  baseEl.value = 'develop';
  await saveText(baseEl);
  assert.deepEqual(calls.pop(), ['config', 'set', 'base', '--', 'develop']);
  assert.equal(baseEl.defaultValue, 'develop');
  assert.deepEqual(SU.saved, ['base', 'Saved']);

  baseEl.value = '';
  await saveText(baseEl);
  assert.deepEqual(calls.pop(), ['config', 'unset', 'base']);
  assert.deepEqual(SU.saved, ['base', 'Back to the default']);

  nextError = 'base: invalid branch';
  baseEl.value = 'bad..name';
  await saveText(baseEl);
  calls.pop();
  assert.equal(SU.err.base, 'invalid branch');
  assert.equal(baseEl.defaultValue, '');

  // 4. saveAmount refuses invalid input without calling hall, and saves valid amounts.
  SU.entries.push({{ key: 'budget.daily', value: '20M', default: '20M', source: 'default', kind: 'string' }});
  domById['set-budget-daily-n'] = {{ value: 'abc' }};
  domById['set-budget-daily-u'] = {{ value: 'M' }};
  const box = {{ dataset: {{ amount: 'budget.daily', keys: 'budget.daily', now: '20M' }} }};
  await saveAmount(box);
  assert.equal(calls.length, 0);
  assert(SU.err['budget.daily']);

  domById['set-budget-daily-n'].value = '50';
  await saveAmount(box);
  assert.deepEqual(calls.pop(), ['config', 'set', 'budget.daily', '--', '50M']);
  assert.equal(SU.err['budget.daily'], undefined);

  // 5. Role card keeps unknown configured model, hides effort for non-Claude, and writes engine:model pair.
  SU.checks = [
    {{ name: 'claude', title: 'Claude Code', kind: 'cli', state: 'ready', access: 'read+write', models: [{{ id: 'opus', label: 'Opus' }}], efforts: ['low', 'high'] }},
    {{ name: 'codex', title: 'OpenAI Codex', kind: 'cli', state: 'ready', access: 'read+write', models: [{{ id: 'gpt-6.3-astra', label: 'GPT 6.3 Astra' }}], efforts: [] }},
  ];
  SU.routes = [{{ role: 'reviewer', engine: 'claude', model: 'custom-old-model', effort: 'high', fallbacks: [] }}];
  const card = roleCard(JOBS.find((j) => j[0] === 'reviewer'));
  assert(card.includes('custom-old-model'));
  assert(card.includes('role-review-effort'));

  SU.pick['role-review'] = {{ engine: 'codex', model: 'gpt-6.3-astra', effort: '' }};
  const codexCard = roleCard(JOBS.find((j) => j[0] === 'reviewer'));
  assert(!codexCard.includes('role-review-effort'));
  await saveRole('review');
  assert.deepEqual(calls.pop(), ['config', 'set', 'roles.review.model', '--', 'codex:gpt-6.3-astra']);

  // 6. The page's own event handlers.
  calls.length = 0;
  const tick = () => new Promise((done) => setImmediate(done));
  const fire = async (type, ev) => {{
    for (const fn of listeners[type]) await fn(ev);
    await SU.queue;
    await tick();
  }};
  const took = () => calls.splice(0);
  const change = (dataset, more) => fire('change', {{ target: {{ dataset, closest: () => null, ...more }} }});
  resetSetup('r');
  SU.entries = [
    {{ key: 'base', value: 'main', default: 'main', source: 'repo', kind: 'string' }},
    {{ key: 'budget.daily', value: '50M', default: '20M', source: 'repo', kind: 'string' }},
  ];

  const limit = {{ limit: 'budget.daily', keys: 'budget.daily' }};
  await change(limit, {{ value: 'none' }});
  assert.deepEqual(took(), [['config', 'set', 'budget.daily', '--', 'none']]);
  await change(limit, {{ value: 'default' }});
  assert.deepEqual(took(), [['config', 'unset', 'budget.daily']]);
  await change({{ switch: 'builder' }}, {{ checked: true }});
  assert.deepEqual(took(), [['config', 'set', 'builder', '--', 'true']]);
  await change({{ choice: 'merge.mode' }}, {{ value: 'auto' }});
  assert.deepEqual(took(), [['config', 'set', 'merge.mode', '--', 'auto']]);
  document.querySelectorAll = () => [{{ value: 'phone' }}];
  await change({{ route: 'notify.route.stuck' }}, {{}});
  assert.deepEqual(took(), [['config', 'set', 'notify.route.stuck', '--', '["phone"]']]);

  const field = {{ dataset: {{ text: 'base' }}, tagName: 'INPUT', value: 'other', defaultValue: 'main', closest: () => null, blur() {{}} }};
  await fire('keydown', {{ key: 'Escape', target: field }});
  assert.equal(field.value, 'main');
  assert.deepEqual(took(), []);
  field.value = 'develop';
  await fire('keydown', {{ key: 'Enter', target: field, preventDefault() {{}} }});
  assert.deepEqual(took(), [['config', 'set', 'base', '--', 'develop']]);

  const amountBox = {{ dataset: {{ amount: 'budget.daily', keys: 'budget.daily', now: '50M' }}, isConnected: true, contains: () => false }};
  const leave = () => fire('focusout', {{ target: {{ closest: () => amountBox }}, relatedTarget: null }});
  domById['set-budget-daily-n'] = {{ value: '70' }};
  domById['set-budget-daily-u'] = {{ value: 'M' }};
  await leave();
  assert.deepEqual(took(), [['config', 'set', 'budget.daily', '--', '70M']]);
  // A cleared amount goes back to the default, and says so.
  domById['set-budget-daily-n'].value = '';
  await leave();
  assert.deepEqual(took(), [['config', 'unset', 'budget.daily']]);
  assert.deepEqual(SU.saved, ['budget.daily', 'Back to the default']);
  // A field that showed no amount (no limit) was not cleared.
  amountBox.dataset.now = '';
  await leave();
  assert.deepEqual(took(), []);

  await fire('click', {{ target: {{ closest: () => ({{ dataset: {{ topic: '' }} }}) }} }});
  const topicCall = took();
  assert.equal(topicCall.length, 1);
  assert.deepEqual(topicCall[0].slice(0, 4), ['config', 'set', 'notify.phone', '--']);
  assert.equal(topicCall[0][4], 'ntfy://ntfy.sh/hallmark-00010f10247f80ff');

  // 7. Engines are checked on opening their step and on "Check again" only.
  resetSetup('r');
  const checksRun = () => calls.filter((a) => a[0] === 'engines' && a[1] === 'check');
  for (const [step] of [...SETUP_STEPS, ...MORE]) {{
    if (step === 'engines') continue;
    const from = calls.length;
    await settings(step);
    await tick();
    const expected = ['config list'];
    if (step === 'roles') expected.push('engines roles');
    if (step === 'system') expected.push('daemon status', 'extensions');
    assert.deepEqual(calls.slice(from).map(a => a.join(' ')), expected, step);
  }}
  await fire('click', {{ target: {{ closest: () => ({{ dataset: {{ doctor: '' }} }}) }} }});
  assert.deepEqual(calls.at(-1), ['doctor']);
  assert.equal(checksRun().length, 0);
  // A fix that worked checks again; one that failed leaves the checks.
  const integrationCard = (state, detail) => ({{ name: 'codex', title: 'OpenAI Codex', state: 'ready', detail: '', steps: [], integration: {{ ok: state === 'ok', parts: ['hooks', 'plugin', 'mcp'].map((name) => ({{ name, state, detail }})) }} }});
  const originalHall = global.hall;
  let repaired = false;
  global.hall = async (args) => {{
    const result = await originalHall(args);
    if (args[0] === 'engines' && args[1] === 'check') {{
      result.reply.checks = [integrationCard(repaired ? 'ok' : 'missing', '')];
    }}
    return result;
  }};
  await settings('engines');
  await tick();
  assert.deepEqual(checksRun(), [['engines', 'check']]);
  assert.equal(checkOf('codex').integration.ok, false);
  // Keep a stale Codex check and another engine's setup in flight across repair.
  let releaseCheck, releaseSetup;
  const checkingHall = global.hall;
  global.hall = async (args) => {{
    const result = await checkingHall(args);
    if (args.join(' ') === 'engines check codex') await new Promise(resolve => releaseCheck = resolve);
    if (args.join(' ') === 'setup gemini') await new Promise(resolve => releaseSetup = resolve);
    return result;
  }};
  SU.checks.push({{ ...integrationCard('missing', ''), name: 'gemini' }});
  SU.checkErr = 'previous check failed';
  SU.setupErr.codex = 'previous setup failed';
  const pendingSetup = setupEngine('gemini');
  const stale = checkEngines('codex');
  await tick();
  await settings('system');
  calls.length = 0;
  global.run = async (cmd) => {{ calls.push(['run', cmd]); return {{ reply: {{}} }}; }};
  const allowed = ['claude', 'antigravity', 'codex', 'gemini', 'opencode'].map(e => 'hall setup ' + e);
  const refused = ['hall setup', 'hall setup other', 'hall setup codex --dry-run'];
  SU.doctor = {{reply: {{healthy: false, checks: [...allowed, ...refused].map(fix => ({{fix}})),
    next: ['hall setup codex', 'hall reindex']}}}};
  const system = await systemStep();
  const buttons = [...system.matchAll(/data-fix="([^"]+)">Fix it/g)].map(m => m[1]);
  assert.deepEqual(buttons, allowed);
  assert.match(system, /data-run="hall reindex" title="hall reindex"/);
  assert.doesNotMatch(system, /data-run="hall setup codex"/);
  calls.length = 0;
  const fix = () => fire('click', {{ target: {{ closest: () => ({{ dataset: {{ fix: buttons[2] }} }}) }} }});
  await fix();
  assert.deepEqual(took(), [['run', 'hall setup codex'], ['doctor']]);
  repaired = true;
  assert.equal(SU.checks, null);
  assert.equal(SU.checkErr, null);
  assert.equal(SU.setupErr.codex, undefined);
  assert.deepEqual(SU.doctor, {{ reply: {{}} }});
  releaseCheck();
  await stale;
  assert.equal(SU.checks, null, 'stale check restored missing hooks');
  releaseSetup();
  await pendingSetup;
  assert.equal(SU.checks, null, 'named refresh populated an invalidated cache');
  global.hall = checkingHall;
  global.run = async () => ({{ error: {{ message: 'no' }} }});
  await fix();
  assert.deepEqual(took(), []);
  await settings('engines');
  await tick();
  assert.equal(checkOf('codex').integration.ok, true);
  global.hall = originalHall;
  await settings('engines');
  await tick();
  assert.deepEqual(checksRun(), [['engines', 'check']]);
  await fire('click', {{ target: {{ closest: () => ({{ dataset: {{ check: 'codex' }} }}) }} }});
  assert.deepEqual(checksRun(), [['engines', 'check'], ['engines', 'check', 'codex']]);

  // 8. An inherited effort is the default, not something "Automatic" removes.
  SU.entries = [];
  SU.checks = [{{ name: 'claude', title: 'Claude Code', kind: 'cli', state: 'ready', access: 'read+write', models: [], efforts: ['low', 'high'] }}];
  SU.routes = [{{ role: 'reviewer', engine: 'claude', model: 'opus', effort: 'high', fallbacks: [] }}];
  SU.pick = {{}};
  const reviewer = JOBS.find((j) => j[0] === 'reviewer');
  assert(!roleCard(reviewer).includes('Automatic'));
  assert(roleCard(reviewer).includes('(default)'));
  SU.entries = [{{ key: 'roles.review.effort', value: 'high', source: 'repo' }}];
  assert(roleCard(reviewer).includes('Automatic'));

  // 8a. A job, and one AI for every job, can use an exact Claude model.
  SU.checks[0].models = [{{ id: 'opus', label: 'Latest Opus' }}, {{ id: 'claude-opus-5-6', label: 'Opus 5.6' }}];
  SU.entries.push({{ key: 'engines.fallback', value: [], default: [], source: 'default', kind: 'list' }});
  global.hall = async (args) => {{ calls.push(args); return {{ reply: {{}} }}; }};
  const pick = (where, part, value) => change({{ pick: where, part }}, {{ value }});
  const wrote = () => took().filter((c) => c[1] === 'set').map((c) => `${{c[2]}} ${{c[4]}}`);
  const reviewCard = roleCard(reviewer);
  assert(reviewCard.includes('Opus 5.6'));
  assert(!reviewCard.includes('Recommended mix'));
  took();
  await pick('role-review', 'model', 'claude-opus-5-6');
  assert.deepEqual(wrote(), ['roles.review.model claude:claude-opus-5-6']);
  // Fallback picker defaults Claude to opus, omits Recommended mix, and can add an exact model.
  await pick('fallback', 'engine', 'claude');
  assert.equal(SU.pick.fallback.model, 'opus');
  const fbHtml = fallbackCard();
  assert(fbHtml.includes('Opus 5.6'));
  assert(!fbHtml.includes('Recommended mix'));
  took();
  await fire('click', {{ target: {{ closest: () => ({{ dataset: {{ fbAdd: '' }} }}) }} }});
  assert.deepEqual(wrote(), ['engines.fallback ["claude:opus"]']);
  await pick('fallback', 'engine', 'claude');
  await pick('fallback', 'model', 'claude-opus-5-6');
  took();
  await fire('click', {{ target: {{ closest: () => ({{ dataset: {{ fbAdd: '' }} }}) }} }});
  assert.deepEqual(wrote(), ['engines.fallback ["claude:claude-opus-5-6"]']);
  const quickPick = async (model) => {{
    SU.checks = [{{ name: 'claude', title: 'Claude Code', kind: 'cli', state: 'ready', access: 'read+write', models: [{{ id: 'claude-opus-5-6', label: 'Opus 5.6' }}] }}];
    SU.pick = {{}};
    SU.err = {{}};
    domById['quick-engine'] = {{ value: 'claude' }};
    await pick('quick', 'engine', 'claude');
    assert(rolesStep().includes('Recommended mix'));
    if (model) await pick('quick', 'model', model);
    took();
    await quickSetup();
    return wrote();
  }};
  const mix = await quickPick('');
  assert(mix.includes('roles.review.model claude:opus') && mix.includes('roles.fix.model claude:sonnet'), String(mix));
  const all = await quickPick('claude-opus-5-6');
  assert.equal(all.length, JOBS.length);
  assert(all.every((c) => c.endsWith(' claude:claude-opus-5-6')), String(all));
  assert.deepEqual(await quickPick('*other'), []);
  assert(SU.err.quick);
  // Non-Claude quick picker never offers Recommended mix and refuses when no model is picked.
  SU.checks = [{{ name: 'gemini', title: 'Gemini CLI', kind: 'cli', state: 'ready', access: 'read+write', models: [] }}];
  SU.pick = {{}};
  SU.err = {{}};
  domById['quick-engine'] = {{ value: 'gemini' }};
  assert(!rolesStep().includes('Recommended mix'));
  took();
  await quickSetup();
  assert.deepEqual(wrote(), []);
  assert(SU.err.quick);
  SU.pick = {{}};
  SU.err = {{}};

  // 8b. A card says what the engine has of Hallmark; its button sets it up
  // and asks again, and a failure is shown on the card.
  SU.checks = [integrationCard('outdated', 'calls a different hall binary')];
  for (const w of ['Hooks', 'Plugin and skills', 'MCP tools', 'calls a different hall binary', 'data-setup-engine="codex"']) assert(engineCard(SU.checks[0]).includes(w), w);
  let ran = [];
  SU.checking.add('codex');
  assert.match(integrationRows(SU.checks[0]), /data-setup-engine="codex" disabled/);
  SU.checking.delete('codex');
  global.hall = async (args) => {{ ran.push(args.join(' ')); return {{ reply: {{ checks: [integrationCard('ok', '')] }} }}; }};
  await setupEngine('codex');
  assert.deepEqual(ran.filter((x) => /^(setup|engines check)/.test(x)), ['setup codex', 'engines check codex']);
  assert(SU.checks[0].integration.ok);
  global.hall = async () => ({{ error: {{ message: 'config.toml is not valid TOML' }} }});
  await setupEngine('codex');
  assert(engineCard(SU.checks[0]).includes('config.toml is not valid TOML'));
  assert(!SU.setting.has('codex'));

  // 9. The notifications step names the file hall writes to.
  global.hall = async (args) => ({{ reply: args[0] === 'config' ? {{ entries: [], repo_file: '/r/.hallmark.toml', notify_file: '/u/config.toml' }} : {{}} }});
  assert((await settings('notify')).includes('/u/config.toml'));
  assert((await settings('automation')).includes('/r/.hallmark.toml'));
}})().catch((e) => {{ console.error(e); process.exitCode = 1; }});
"#
    );
    // A file: Windows can't take a script this long as an argument.
    let script_file = env.root.join("wizard.test.js");
    std::fs::write(&script_file, script).unwrap();
    let result = std::process::Command::new("node")
        .arg(&script_file)
        .output();
    if let Err(e) = &result
        && e.kind() == std::io::ErrorKind::NotFound
    {
        assert!(
            std::env::var_os("CI").is_none(),
            "node is needed to test settings.js"
        );
        eprintln!("SKIPPED: node isn't installed, so settings.js was not run");
        return;
    }
    let output = result.unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

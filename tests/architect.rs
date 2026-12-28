//! The Architect (ADR 0099): picks a new project's stack before the Builder
//! starts on the foundation, with the fake runner.

use std::path::PathBuf;

use crate::common::{Env, Reply, assert_confined, git, p};
use serde_json::{Value, json};

const NOTE: &str = "docs/stack.md";

/// A project made from `brief`, its plan applied and its foundation started.
struct Project {
    env: Env,
    dir: PathBuf,
    wt: PathBuf,
}

fn story(title: &str) -> Value {
    json!({
        "request": title, "title": title, "criteria": [format!("{title} works")],
        "priority": "next", "duplicate_of": "", "reason": "", "question": "",
        "options": [], "default": ""
    })
}

impl Project {
    fn new(brief: &str) -> Project {
        let env = Env::new();
        let dir = env.root.join("box");
        let script = env.script(json!([
            {"role": "pm", "structured": {"stories": [story("Keep recipes")]}},
            {"role": "intake", "structured": {"decisions": [{
                "stories": [2], "decision": "new", "target": "", "after": [], "paths": [],
                "estimate_lines": 40, "approach": "", "reason": "it fits"
            }]}},
        ]));
        let at = p(&dir);
        let args = ["project", "new", "box", "--path", &at, "--brief", brief];
        ok(env.hall_fake(&env.root, &script, &args));
        ok(env.hall(&dir, &["plan", "apply", "P-1"]));
        let mut project = Project {
            env,
            dir,
            wt: PathBuf::new(),
        };
        project.wt = project.start("H-0001");
        project
    }

    fn start(&self, id: &str) -> PathBuf {
        let r = ok(self.env.hall(&self.dir, &["start", id]));
        PathBuf::from(r["worktree"].as_str().unwrap())
    }

    /// One pass of the Builder's worker for each of `passes`, and what each
    /// did.
    fn passes(&self, steps: Value, passes: usize) -> Vec<String> {
        let script = self.env.script(steps);
        let now = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(5);
        let args = ["daemon", "run", "--once", "--only", "builder"];
        (0..passes)
            .map(|_| {
                let r = ok(self.env.hall_fake_at(&self.dir, &script, now, &args));
                r["steps"][0].to_string()
            })
            .collect()
    }

    /// One pass of the Builder's worker, `mins` from now, with a script that
    /// goes on where the last pass left it.
    fn pass_at(&self, script: &std::path::Path, mins: i64) -> Value {
        let now = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(mins);
        let args = ["daemon", "run", "--once", "--only", "builder"];
        ok(self.env.hall_fake_at(&self.dir, script, now, &args))["steps"][0].clone()
    }

    fn calls(&self, role: &str) -> Vec<Value> {
        let calls = self.env.fake_calls().into_iter();
        calls.filter(|c| c["role"] == role).collect()
    }

    fn events(&self, kind: &str) -> Vec<Value> {
        let path = self.dir.join(".git/hallmark/items/H-0001/events.jsonl");
        let text = std::fs::read_to_string(path).unwrap();
        text.lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .filter(|e| e["event"] == kind)
            .collect()
    }
}

fn ok(r: Reply) -> Value {
    assert_eq!(r.code, 0, "{}", r.stdout);
    r.json
}

fn picks(stack: &str) -> Value {
    json!({"role": "architect", "structured": {
        "stack": stack, "note": "## Why\n\nIt suits a small site."
    }})
}

/// Commits a file and proposes the item.
fn builds() -> Value {
    json!({
        "role": "builder",
        "files": {"app.txt": "app\n"},
        "run": [
            "git add -A",
            "git commit -qm \"feat: app\"",
            "{hall} propose-ready --summary Set-up. --tested \"it starts\"",
        ],
    })
}

#[test]
fn the_architect_picks_the_stack_before_the_builder_starts() {
    let brief = "Family recipes in one place, in SvelteKit.";
    let project = Project::new(brief);
    let base = git(&project.wt, &["rev-parse", "HEAD"]);
    let did = project.passes(json!([picks("SvelteKit"), builds()]), 1);
    assert!(did[0].contains("SvelteKit"), "{did:?}");

    // Its own agent and schema, the brief, a cap, and nothing that writes.
    let calls = project.calls("architect");
    assert_eq!(calls.len(), 1);
    let c = &calls[0];
    assert_eq!(c["agent"], "hallmark:architect");
    let schema: Value = serde_json::from_str(c["json_schema"].as_str().unwrap()).unwrap();
    assert_eq!(schema["required"], json!(["stack", "note"]));
    assert_eq!(c["max_budget_usd"], 0.5);
    assert_eq!(c["cwd"], p(&project.wt));
    assert_eq!(
        c["allowed_tools"],
        json!(["Read", "Grep", "Glob", "StructuredOutput"])
    );
    assert_eq!(c["read_only"], true);
    assert!(c.get("permission_mode").is_none(), "{c}");
    assert_confined(c);
    let agent = hallmark::plugin::file("agents/architect.md");
    assert!(agent.contains("\ntools: Read, Grep, Glob, StructuredOutput\n"));

    // The stack the brief names is what it is told to pick, and what is
    // recorded.
    let prompt = c["prompt"].as_str().unwrap();
    assert!(prompt.contains(brief), "{prompt}");
    assert!(
        prompt.contains("When the brief names a stack, pick that one"),
        "{prompt}"
    );
    let note = git(&project.wt, &["show", &format!("HEAD:{NOTE}")]);
    assert_eq!(
        note,
        "# Stack: SvelteKit\n\n## Why\n\nIt suits a small site."
    );

    // hall committed the note, alone, before the Builder's first run.
    assert_eq!(
        git(&project.wt, &["diff", "--name-only", &base, "HEAD"]),
        NOTE
    );
    assert_eq!(git(&project.wt, &["status", "--porcelain"]), "");
    assert!(project.calls("builder").is_empty());
    let usage = &project.events("usage")[0];
    assert_eq!(usage["role"], "architect");
    assert_eq!(usage["actor"], "architect");

    // The Builder is pointed to it, and the Architect doesn't run again.
    let did = project.passes(json!([builds()]), 1);
    assert!(did[0].contains("built and sent to review"), "{did:?}");
    let prompt = project.calls("builder")[0]["prompt"].to_string();
    assert!(prompt.contains(NOTE), "{prompt}");
    assert_eq!(project.calls("architect").len(), 1);
}

#[test]
fn a_builder_retry_does_not_pay_for_the_architect_again() {
    let project = Project::new("Family recipes");
    // The failed run even removes the note: the commit is what counts.
    let fails = json!({
        "role": "builder", "fail": "timeout",
        "run": ["git rm -q docs/stack.md", "git commit -qm \"chore: tidy\""],
    });
    let did = project.passes(
        json!([picks("Rails"), fails, picks("Django"), {
            "role": "builder", "result": "Not yet."
        }]),
        3,
    );
    assert!(did[1].contains("failed"), "{did:?}");
    assert_eq!(project.calls("architect").len(), 1);
    assert_eq!(project.calls("builder").len(), 2);
}

#[test]
fn an_architect_that_gives_no_stack_is_tried_once_more_then_held() {
    let no_note = json!({"role": "architect", "structured": {"stack": "Rails", "note": " "}});
    for answer in [picks("  "), no_note] {
        let project = Project::new("Family recipes");
        let fails = json!({"role": "architect", "fail": "budget"});
        let did = project.passes(json!([fails, answer, builds()]), 3);
        assert!(did[0].contains("architect"), "{did:?}");
        assert!(did[2].contains("idle"), "{did:?}");
        assert_eq!(project.calls("architect").len(), 2);
        assert!(project.calls("builder").is_empty(), "no stack, no build");
        let held = &project.events("held")[0];
        assert_eq!(held["kind"], "run_failed");
        assert_eq!(held["actor"], "architect");
        assert_eq!(project.events("run_failed")[0]["actor"], "architect");
        assert!(!project.wt.join(NOTE).exists());
    }
}

#[test]
fn the_plan_limit_pauses_the_architect_and_it_runs_after_the_reset() {
    let project = Project::new("Family recipes");
    let limit = json!({"role": "architect", "fail": "rate_limit"});
    let script = json!([limit, picks("Rails")]);
    let script = project.env.script(script);
    let step = project.pass_at(&script, 5);
    assert_eq!(step["progress"], "pause", "{step}");
    assert!(project.events("run_failed").is_empty());
    assert!(project.events("held").is_empty());
    assert!(project.calls("builder").is_empty());

    let step = project.pass_at(&script, 600);
    assert!(step.to_string().contains("Rails"), "{step}");
    assert_eq!(project.calls("architect").len(), 2);
}

#[test]
fn a_spent_daily_budget_pauses_before_the_architect() {
    let project = Project::new("Family recipes");
    let config = project.dir.join(".hallmark.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    let mut lines: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("daily"))
        .collect();
    let at = match lines.iter().position(|l| l.starts_with("[budget]")) {
        Some(at) => at,
        None => {
            lines.push("[budget]");
            lines.len() - 1
        }
    };
    lines.insert(at + 1, "daily = \"$0\"");
    let text = lines.join("\n") + "\n";
    std::fs::write(&config, text).unwrap();
    let script = project.env.script(json!([picks("Rails")]));
    let step = project.pass_at(&script, 5);
    assert_eq!(step["progress"], "pause", "{step}");
    assert!(step.to_string().contains("daily budget"), "{step}");
    assert!(project.calls("architect").is_empty());
    assert!(project.events("held").is_empty());
}

#[test]
fn the_persons_words_reach_the_architect_and_then_the_builder() {
    let project = Project::new("Family recipes");
    let fails = json!({"role": "architect", "fail": "budget"});
    project.passes(json!([fails, fails]), 2);
    let args = ["retry", "H-0001", "--reason", "use Django"];
    ok(project.env.hall(&project.dir, &args));
    project.passes(json!([picks("Django"), builds()]), 2);
    let architect = project.calls("architect")[2]["prompt"].to_string();
    assert!(architect.contains("use Django"), "{architect}");
    let builder = project.calls("builder")[0]["prompt"].to_string();
    assert!(builder.contains("use Django"), "{builder}");
}

#[test]
fn a_foundation_with_a_commit_gets_no_architect() {
    let project = Project::new("Family recipes");
    crate::common::commit_file(&project.wt, "app.txt", "built by hand\n");
    let not_yet = json!({"role": "builder", "result": "Not yet."});
    project.passes(json!([not_yet]), 1);
    assert!(project.calls("architect").is_empty());
    let prompt = project.calls("builder")[0]["prompt"].to_string();
    assert!(!prompt.contains(NOTE), "{prompt}");
}

#[test]
fn a_foundation_with_an_earlier_runs_files_gets_no_architect() {
    let project = Project::new("Family recipes");
    // What a Builder run from before the Architect left: its files, and then
    // the end of its stream.
    std::fs::write(project.wt.join("app.txt"), "half\n").unwrap();
    let hall = hallmark::journal::Hall::new(&project.dir.join(".git"));
    let runs = hall.item_runs("H-0001".parse().unwrap());
    std::fs::create_dir_all(&runs).unwrap();
    std::fs::write(runs.join("20260101T000000Z-builder.jsonl"), "").unwrap();
    let not_yet = json!({"role": "builder", "result": "Not yet."});
    project.passes(json!([not_yet]), 1);
    assert!(project.calls("architect").is_empty());
    assert_eq!(project.calls("builder").len(), 1);
}

#[cfg(unix)]
#[test]
fn status_names_the_architects_run() {
    let project = Project::new("Family recipes");
    let seen = project.env.root.join("status.json");
    let mut step = picks("Rails");
    step["run"] = json!([format!("{{hall}} status H-0001 > \"{}\"", p(&seen))]);
    project.passes(json!([step]), 1);
    let seen = std::fs::read_to_string(seen).unwrap();
    assert!(seen.contains("Picking the stack: sonnet"), "{seen}");
}

#[cfg(unix)]
#[test]
fn a_note_that_cannot_be_committed_is_not_left_behind() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::new("Family recipes");
    let hooks = project.dir.join(".git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("pre-commit");
    std::fs::write(&hook, "#!/bin/sh\necho refused >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let did = project.passes(json!([picks("Rails")]), 1);
    assert!(did[0].contains("refused"), "{did:?}");
    assert_eq!(git(&project.wt, &["status", "--porcelain"]), "");
    std::fs::remove_file(&hook).unwrap();
    let did = project.passes(json!([picks("Rails")]), 1);
    assert!(did[0].contains("Rails"), "{did:?}");
}

/// A session that joins during the run owns the worktree: nothing is
/// written there.
#[cfg(unix)]
#[test]
fn a_session_that_takes_over_keeps_its_worktree() {
    let project = Project::new("Family recipes");
    let edit = json!({
        "session_id": "s1", "cwd": p(&project.wt), "tool_name": "Write",
        "tool_input": {"file_path": p(&project.wt.join("a.rs")), "content": ""},
    });
    let input = project.env.root.join("edit.json");
    std::fs::write(&input, edit.to_string()).unwrap();
    let mut step = picks("Rails");
    // A person's session: none of the run's own environment.
    step["run"] = json!([format!(
        "env -u HALL_HEADLESS -u HALL_NO_HOOKS -u HALL_ACTOR {{hall}} hook pre-tool-use < \"{}\"",
        p(&input)
    )]);
    let did = project.passes(json!([step, builds()]), 2);
    assert!(did[0].contains("took it over"), "{did:?}");
    assert!(did[1].contains("idle"), "{did:?}");
    assert!(!project.wt.join(NOTE).exists());
    assert!(project.events("run_failed").is_empty());
}

#[test]
fn later_items_never_start_the_architect() {
    let project = Project::new("Family recipes");
    // The next item of the same plan, and one of its own.
    ok(project.env.hall(
        &project.dir,
        &["drop", "H-0001", "--reason", "the test needs the next one"],
    ));
    project.start("H-0002");
    ok(project.env.hall(&project.dir, &["new", "--title", "Print"]));
    let not_yet = json!({"role": "builder", "result": "Not yet."});
    project.passes(json!([not_yet, not_yet, not_yet, not_yet]), 4);
    let calls = project.calls("builder");
    assert_eq!(calls.len(), 4);
    for c in &calls {
        assert!(!c["prompt"].to_string().contains(NOTE), "{c}");
    }
    assert!(project.calls("architect").is_empty());
}

#[test]
fn existing_repositories_never_start_the_architect() {
    let env = Env::initialized();
    crate::c_support::set_config(&env, "builder", "true");
    env.new_item("Set up the project's foundation");
    let script = env.script(json!([{"role": "builder", "result": "Not yet."}]));
    let now = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(5);
    let args = ["daemon", "run", "--once", "--only", "builder"];
    ok(env.hall_fake_at(&env.repo, &script, now, &args));
    let calls = env.fake_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["role"], "builder");
}

//! The Architect (ADR 0100) and foundation scaffold (ADR 0080): picks a new
//! project's stack before the Builder starts on the foundation, gives the
//! foundation run the chosen registries, checks the scaffolded result before
//! it is proposed, and applies its gates and registries to later items once
//! merged.

use std::path::PathBuf;

use crate::common::{Env, Reply, assert_confined, git, p, run_settings};
use serde_json::{Value, json};

const NOTE: &str = "docs/stack.md";
const SCAFFOLD: &str = "_scaffold";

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
        // Native Windows has no sandbox in `auto`, so no foundation is built.
        if cfg!(windows) {
            let path = project.dir.join(".hallmark.toml");
            let text = std::fs::read_to_string(path).unwrap();
            let text = format!("{text}\n[sandbox]\nmode = \"required\"\n");
            crate::common::commit_file(&project.dir, ".hallmark.toml", &text);
        }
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

    /// One pass of `worker` with `steps`.
    fn worker(&self, worker: &str, steps: Value) -> Value {
        let script = self.env.script(steps);
        let now = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(5);
        let args = ["daemon", "run", "--once", "--only", worker];
        ok(self.env.hall_fake_at(&self.dir, &script, now, &args))["steps"][0].clone()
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

    fn item_events(&self, id: &str, kind: &str) -> Vec<Value> {
        let path = self
            .dir
            .join(format!(".git/hallmark/items/{id}/events.jsonl"));
        let text = std::fs::read_to_string(path).unwrap();
        text.lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .filter(|e| e["event"] == kind)
            .collect()
    }

    fn events(&self, kind: &str) -> Vec<Value> {
        self.item_events("H-0001", kind)
    }

    fn state(&self, id: &str) -> String {
        ok(self.env.hall(&self.dir, &["status", id]))["state"]
            .as_str()
            .unwrap()
            .to_string()
    }
}

fn ok(r: Reply) -> Value {
    assert_eq!(r.code, 0, "{}", r.stdout);
    r.json
}

fn picks_with(stack: &str, registries: &[&str]) -> Value {
    json!({"role": "architect", "structured": {
        "stack": stack,
        "note": "## Why\n\nIt suits a small site.",
        "registries": registries,
    }})
}

fn picks(stack: &str) -> Value {
    picks_with(stack, &["registry.npmjs.org"])
}

fn foundation_config(gates: &[&str], domains: &[&str]) -> String {
    let g = gates
        .iter()
        .map(|x| json!(x).to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let d = domains
        .iter()
        .map(|x| format!("\"{x}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let caches = if domains.is_empty() {
        ""
    } else {
        "private_caches = true\n"
    };
    format!(
        "base = \"main\"\nbuilder = true\ngates = [{g}]\n\n\
         [budget]\nper_item = \"2M\"\n\n\
         [sandbox]\ndomains = [{d}]\n{caches}"
    )
}

/// Where a run's npm downloads to, when it isn't the person's own cache.
fn npm_cache(call: &Value) -> Option<String> {
    let env = call["env"].as_array()?;
    let var = env.iter().find(|v| v[0] == "npm_config_cache")?;
    Some(var[1].as_str()?.to_string())
}

const SMOKE: &str = if cfg!(windows) {
    "tests\\smoke.test.cmd"
} else {
    "sh tests/smoke.test.sh"
};

fn smoke(wt: &std::path::Path) {
    crate::common::commit_file(wt, "tests/smoke.test.sh", SMOKE_SCRIPT);
    crate::common::commit_file(wt, "tests/smoke.test.cmd", SMOKE_CMD);
}

const SMOKE_SCRIPT: &str = "git grep -q . -- package.json Makefile && echo ok 1 - project\n";
const SMOKE_CMD: &str = "@git grep -q . -- package.json Makefile && echo ok 1 - project\n";

/// Commits a scaffolded project at the root with a passing test, gates and
/// registries, and proposes the foundation item.
fn builds_with(gates: &[&str], domains: &[&str]) -> Value {
    json!({
        "role": "builder",
        "files": {
            "app.txt": "app\n",
            "package.json": "{}\n",
            "tests/smoke.test.sh": SMOKE_SCRIPT,
            "tests/smoke.test.cmd": SMOKE_CMD,
            ".hallmark.toml": foundation_config(gates, domains),
        },
        "run": [
            "git add -A",
            "git commit -qm \"feat: scaffold\"",
            "{hall} propose-ready --summary Set-up. --tested \"it starts and tests pass\"",
        ],
    })
}

fn builds() -> Value {
    builds_with(&[SMOKE], &["registry.npmjs.org"])
}

/// What the pass that ran `builds*` did.
fn reviewed(did: &[String]) {
    assert!(did[0].contains("built and sent to review"), "{did:?}");
}

/// `hall propose-ready` as the foundation's Builder runs it in its sandbox.
fn propose(project: &Project) -> Reply {
    let mut cmd = project.env.cmd(&project.wt);
    cmd.env("HALL_ACTOR", "builder")
        .env("HALL_HEADLESS", "1")
        .env("HALL_FOUNDATION_GATES", "1")
        .args(["propose-ready", "--summary", "App", "--tested", "smoke"]);
    let out = cmd.output().unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    Reply {
        code: out.status.code().unwrap(),
        json: serde_json::from_str(&stdout).unwrap_or_default(),
        stdout,
    }
}

fn approve() -> Value {
    json!({
        "role": "reviewer",
        "structured": {
            "summary": "Looks good.",
            "findings": [],
            "prior": [],
            "learnings": [],
        }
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
    assert_eq!(schema["required"], json!(["stack", "note", "registries"]));
    assert_eq!(c["max_budget_usd"], 0.5);
    assert_eq!(c["cwd"], p(&project.wt));
    assert_eq!(
        c["allowed_tools"],
        json!(["Read", "Grep", "Glob", "StructuredOutput"])
    );
    assert_eq!(c["read_only"], true);
    assert_eq!(npm_cache(c), None);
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

    // The Builder gets the stack note, the scaffold rules and the registries,
    // and the Architect doesn't run again.
    let did = project.passes(json!([builds()]), 1);
    reviewed(&did);
    let bcall = &project.calls("builder")[0];
    assert_confined(bcall);
    let prompt = bcall["prompt"].as_str().unwrap();
    for part in [
        NOTE,
        SCAFFOLD,
        "Run the stack's own generator in a temporary subdirectory (`_scaffold`)",
        "Move everything the generator creates (including dotfiles",
        "up to the repository root",
        "remove `_scaffold` completely",
        "Keep every file already in the repository",
        "## Scaffolding the foundation",
        "registry.npmjs.org",
        "gates",
        "[sandbox] domains",
    ] {
        assert!(prompt.contains(part), "{part} missing from:\n{prompt}");
    }
    let tools: Vec<&str> = bcall["allowed_tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect();
    // The stack's own commands, never bare `Bash` (ADR 0109).
    assert!(!tools.contains(&"Bash"), "{tools:?}");
    assert!(tools.contains(&"Bash(npm create:*)"), "{tools:?}");
    let sandbox = &run_settings(bcall)["sandbox"];
    assert_eq!(
        sandbox["network"]["allowedDomains"],
        json!(["registry.npmjs.org"])
    );
    // Packages go to the item's own folder, never a shared cache.
    assert_eq!(sandbox["filesystem"]["allowWrite"], json!([]));
    assert!(npm_cache(bcall).unwrap().ends_with("/hall-cache/npm"));
    assert_eq!(project.calls("architect").len(), 1);
}

#[test]
fn foundation_resumes_a_persisted_choice_before_the_note_commit() {
    let project = Project::new("Family recipes");
    project.passes(json!([picks("Node")]), 1);
    git(&project.wt, &["reset", "--hard", "HEAD~1"]);
    project.passes(json!([picks("Django")]), 1);
    assert_eq!(project.calls("architect").len(), 1);
    assert!(git(&project.wt, &["show", "HEAD:docs/stack.md"]).contains("Node"));
}

#[test]
fn a_note_written_but_not_committed_is_committed_by_the_next_pass() {
    let project = Project::new("Family recipes");
    project.passes(json!([picks("Node")]), 1);
    // The daemon stopped between writing the note and committing it.
    git(&project.wt, &["reset", "-q", "HEAD~1"]);
    assert!(project.wt.join(NOTE).exists());
    project.passes(json!([picks("Django")]), 1);
    assert!(project.events("held").is_empty());
    assert_eq!(project.calls("architect").len(), 1);
    assert!(git(&project.wt, &["show", "HEAD:docs/stack.md"]).contains("Node"));
}

#[test]
fn a_persons_edit_to_an_uncommitted_note_is_left_alone() {
    let project = Project::new("Family recipes");
    project.passes(json!([picks("Node")]), 1);
    git(&project.wt, &["reset", "-q", "HEAD~1"]);
    let note = project.wt.join(NOTE);
    std::fs::write(&note, "Use Django instead.").unwrap();
    project.passes(json!([]), 1);
    assert_eq!(project.events("held").len(), 1);
    assert_eq!(
        std::fs::read_to_string(note).unwrap(),
        "Use Django instead."
    );
}

#[test]
fn a_root_project_can_have_nested_manifests() {
    for (registries, files) in [
        (
            vec!["registry.npmjs.org"],
            vec!["mix.exs", "assets/package.json"],
        ),
        (vec![], vec!["build.sbt", "project/plugins.sbt"]),
        (vec![], vec!["App.sln", "src/App/App.csproj"]),
        (vec![], vec!["hugo.toml", "static/index.html"]),
        (
            vec![],
            vec!["template.yaml", "hello_world/requirements.txt"],
        ),
        (vec![], vec!["firebase.json", "functions/package.json"]),
    ] {
        let project = Project::new("Family recipes");
        project.passes(json!([picks_with("Some stack", &registries)]), 1);
        let wt = &project.wt;
        for file in files.iter().chain(&["tests/smoke.test.txt"]) {
            crate::common::commit_file(wt, file, "x");
        }
        let cfg = foundation_config(&["echo ok 1 - project"], &registries);
        crate::common::commit_file(wt, ".hallmark.toml", &cfg);
        ok(propose(&project));
    }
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
        json!([
            picks_with("Rust", &["crates.io", "index.crates.io", "static.crates.io"]),
            fails,
            picks("Django"),
            {"role": "builder", "result": "Not yet."}
        ]),
        3,
    );
    assert!(did[1].contains("failed"), "{did:?}");
    assert_eq!(project.calls("architect").len(), 1);
    let bcalls = project.calls("builder");
    assert_eq!(bcalls.len(), 2);
    // Both the first run and the retry get the Architect's registries.
    if !cfg!(windows) {
        for c in &bcalls {
            assert_eq!(
                run_settings(c)["sandbox"]["network"]["allowedDomains"],
                json!(["crates.io", "index.crates.io", "static.crates.io"])
            );
            let files = &run_settings(c)["sandbox"]["filesystem"];
            assert_eq!(files["allowWrite"], json!([]));
        }
    }
}

#[test]
fn an_architect_that_gives_no_stack_is_tried_once_more_then_held() {
    let no_note = json!({"role": "architect", "structured": {
        "stack": "Rails", "note": " ", "registries": ["rubygems.org"]
    }});
    let bad_reg = json!({"role": "architect", "structured": {
        "stack": "Rails", "note": "## Why\n\nOk.", "registries": ["*.rubygems.org"]
    }});
    let missing_reg = json!({"role": "architect", "structured": {
        "stack": "Rails", "note": "## Why\n\nOk."
    }});
    for answer in [picks("  "), no_note, bad_reg, missing_reg] {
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

/// Only Claude Code's sandbox limits the hosts a generator reaches, so no
/// other engine, and no run without that sandbox, builds a foundation.
#[test]
fn only_a_sandboxed_claude_builds_a_foundation() {
    let custom = "roles.build.engine = 'mine'\n[engines.custom.mine]\ncommand = 'mine'";
    for config in [
        "sandbox.mode = 'off'",
        "roles.build.engine = 'codex'",
        "roles.build.engine = 'codex'\nroles.build.fallback = ['claude:sonnet']",
        custom,
    ] {
        let project = Project::new("Family recipes");
        project.passes(json!([picks("Node")]), 1);
        let text = format!("base = 'main'\nbuilder = true\n{config}\n");
        std::fs::write(project.dir.join(".hallmark.toml"), text).unwrap();
        let did = project.passes(json!([builds()]), 2);
        assert!(did[0].contains("held"), "{config}: {did:?}");
        assert!(did[1].contains("idle"), "{config}: {did:?}");
        assert!(project.calls("builder").is_empty(), "{config}");
        let reason = project.events("held")[0]["reason"].to_string();
        assert!(reason.contains("command sandbox"), "{reason}");
    }
}

#[test]
fn a_foundation_never_falls_back_to_another_engine() {
    let project = Project::new("Family recipes");
    project.passes(json!([picks("Node")]), 1);
    let path = project.dir.join(".hallmark.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    let fallback = "roles.build.fallback = ['codex:gpt-5']";
    std::fs::write(path, format!("{fallback}\n{text}")).unwrap();
    let steps = json!([
        {"role": "builder", "fail": "rate_limit"},
        {"role": "builder", "result": "Unexpected fallback"}
    ]);
    project.passes(steps, 1);
    assert_eq!(project.calls("builder").len(), 1);
}

/// Outside the Builder's sandbox nothing of the branch runs: the item waits
/// for a person instead of going to review.
#[test]
fn foundation_gates_never_run_outside_the_sandbox() {
    let project = Project::new("Family recipes");
    project.passes(json!([picks("Node")]), 1);
    let wt = &project.wt;
    crate::common::commit_file(wt, "package.json", "{}");
    smoke(wt);
    let cfg = foundation_config(&["echo ran > marker"], &["registry.npmjs.org"]);
    crate::common::commit_file(wt, ".hallmark.toml", &cfg);
    let args = ["propose-ready", "--summary", "App", "--tested", "smoke"];
    // Each mark of the Builder's sandbox is needed: two of the three aren't it.
    for (actor, headless, gates) in [
        ("you", false, false),
        ("builder", true, false),
        ("builder", false, true),
        ("agent", true, true),
    ] {
        let mut cmd = project.env.cmd(wt);
        cmd.env_remove("HALL_HEADLESS")
            .env_remove("HALL_FOUNDATION_GATES")
            .env("HALL_ACTOR", actor)
            .args(args);
        if headless {
            cmd.env("HALL_HEADLESS", "1");
        }
        if gates {
            cmd.env("HALL_FOUNDATION_GATES", "1");
        }
        let out = cmd.output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(out.status.success(), "{text}");
        let r: Value = serde_json::from_str(&text).unwrap();
        assert!(!wt.join("marker").exists());
        assert_eq!(project.state("H-0001"), "awaiting_you");
        let note = r["note"].as_str().unwrap();
        assert!(note.contains("did not run these"), "{note}");
        ok(project.env.hall(wt, &["pull-back"]));
    }
}

#[test]
fn a_foundation_must_keep_later_runs_out_of_your_caches_and_in_reach_of_toolchains() {
    let project = Project::new("Family recipes");
    project.passes(json!([picks("Node")]), 1);
    let wt = &project.wt;
    crate::common::commit_file(wt, "package.json", "{}");
    smoke(wt);
    let cfg = foundation_config(&[SMOKE], &["registry.npmjs.org"]);
    let line = "private_caches = true\n";
    for (to, needle) in [
        ("", "private_caches"),
        (
            "private_caches = true\nallow_read = [\"~/.npm\"]\n",
            "`~/.cargo/bin`",
        ),
    ] {
        assert!(cfg.contains(line), "{cfg}");
        crate::common::commit_file(wt, ".hallmark.toml", &cfg.replace(line, to));
        let r = propose(&project);
        let message = r.json["error"]["message"].as_str().unwrap();
        assert!(message.contains(needle), "{message}");
    }
}

/// The Builder's `hall propose-ready` can't read the main checkout, so it
/// loads the worktree's config: the run's own `allow_read` still counts.
#[test]
fn a_shorter_allow_read_holds_when_the_main_config_is_unreadable() {
    let project = Project::new("Family recipes");
    project.passes(json!([picks("Node")]), 1);
    let settings = project.dir.join(".hallmark.toml");
    // `required`: in `auto`, native Windows has no sandbox and builds nothing.
    let short = "base = 'main'\nbuilder = true\n\n[sandbox]\nmode = 'required'\n\
                 allow_read = ['~/.cargo/bin']\n";
    std::fs::write(&settings, short).unwrap();
    let cfg = foundation_config(&[SMOKE], &["registry.npmjs.org"]).replace(
        "private_caches = true",
        "private_caches = true\nallow_read = ['~/.cargo/bin']",
    );
    project.passes(json!([{"role": "builder", "result": "Not yet."}]), 1);
    assert_eq!(project.calls("builder").len(), 1);
    let wt = &project.wt;
    crate::common::commit_file(wt, "package.json", "{}");
    crate::common::commit_file(wt, "app.test.js", "test()");
    crate::common::commit_file(wt, ".hallmark.toml", &cfg);
    smoke(wt);
    std::fs::remove_file(settings).unwrap();

    ok(propose(&project));
}

#[test]
fn foundation_person_uses_the_current_main_allow_read() {
    let project = Project::new("Family recipes");
    project.passes(
        json!([picks("Node"), {"role": "builder", "result": "Not yet."}]),
        2,
    );
    let cfg = foundation_config(&[SMOKE], &["registry.npmjs.org"]).replace(
        "private_caches = true",
        "private_caches = true\nallow_read = ['~/.cargo/bin']\ndeny_read = ['~/.sdkman']",
    );
    std::fs::write(project.dir.join(".hallmark.toml"), &cfg).unwrap();
    let wt = &project.wt;
    crate::common::commit_file(wt, "package.json", "{}");
    crate::common::commit_file(wt, ".hallmark.toml", &cfg);
    smoke(wt);
    ok(propose(&project));
}

#[test]
fn foundation_requires_explicit_domains_and_every_chosen_registry() {
    let no_domains = String::from("gates = [\"git --version\"]\n");
    for (chosen, cfg, missing) in [
        (vec![], no_domains, "[sandbox] domains"),
        (
            vec!["crates.io", "index.crates.io"],
            foundation_config(&["git --version"], &["crates.io"]),
            "index.crates.io",
        ),
    ] {
        let project = Project::new("Family recipes");
        project.passes(json!([picks_with("Rust", &chosen)]), 1);
        let wt = &project.wt;
        crate::common::commit_file(wt, "Makefile", "all:");
        crate::common::commit_file(wt, "src/lib.rs", "#[test] fn smoke() {}");
        crate::common::commit_file(wt, ".hallmark.toml", &cfg);
        let args = ["propose-ready", "--summary", "App", "--tested", "smoke"];
        let r = project.env.hall(wt, &args);
        assert_ne!(r.code, 0);
        let message = r.json["error"]["message"].as_str().unwrap();
        assert!(message.contains(missing), "{message}");
        assert_eq!(project.state("H-0001"), "development");
    }
}

#[test]
fn foundation_accepts_inline_tests_and_explicitly_empty_registry_choices() {
    for (path, test) in [
        ("src/lib.rs", "#[test] fn smoke() {}"),
        ("src/lib.rs", "#[tokio::test] async fn smoke() {}"),
        ("src/main.zig", "test \"smoke\" {}"),
    ] {
        let project = Project::new("Family recipes");
        project.passes(json!([picks_with("No dependencies", &[])]), 1);
        let wt = &project.wt;
        crate::common::commit_file(wt, "Makefile", "all:");
        crate::common::commit_file(wt, path, test);
        smoke(wt);
        let cfg = foundation_config(&[SMOKE], &[]);
        crate::common::commit_file(wt, ".hallmark.toml", &cfg);
        ok(propose(&project));
    }
}

#[test]
fn foundation_propose_ready_checks_scaffold_layout_files_config_and_tests() {
    let project = Project::new("Family recipes in SvelteKit");
    project.passes(json!([picks("SvelteKit")]), 1);
    let wt = &project.wt;

    let propose = || propose(&project);
    let refuse = |needle: &str| {
        let r = propose();
        assert_ne!(r.code, 0, "expected refusal for {needle}: {}", r.stdout);
        let msg = r.json["error"]["message"]
            .as_str()
            .unwrap_or(&r.stdout)
            .to_lowercase();
        assert!(msg.contains(needle), "expected `{needle}` in `{msg}`");
        assert_eq!(project.state("H-0001"), "development");
    };
    let commit = |msg: &str| {
        git(wt, &["add", "-A"]);
        git(wt, &["commit", "-qm", msg]);
    };
    let write_cfg = |gates: &[&str], domains: &[&str]| {
        std::fs::write(wt.join(".hallmark.toml"), foundation_config(gates, domains)).unwrap();
    };

    // 1. Project left inside a subdirectory (no new file at repository root).
    std::fs::create_dir_all(wt.join("myapp/tests")).unwrap();
    std::fs::write(wt.join("myapp/package.json"), "{}\n").unwrap();
    std::fs::write(wt.join("myapp/tests/app.test.js"), "ok\n").unwrap();
    write_cfg(&["git --version"], &["registry.npmjs.org"]);
    commit("chore: stuck in subdir");
    refuse("repository root");

    std::fs::write(wt.join(".editorconfig"), "root = true").unwrap();
    write_cfg(&["cd myapp && git --version"], &["registry.npmjs.org"]);
    commit("chore: root metadata only");
    refuse("repository root");

    git(wt, &["mv", "myapp", "mysite"]);
    git(wt, &["mv", "mysite/package.json", "mysite/hugo.toml"]);
    write_cfg(&["echo ok 1 - site"], &["registry.npmjs.org"]);
    commit("chore: Hugo site still under mysite");
    refuse("repository root");

    // 2. Leftover committed `_scaffold` directory.
    std::fs::write(wt.join("package.json"), "{}\n").unwrap();
    std::fs::create_dir_all(wt.join("tests")).unwrap();
    std::fs::write(wt.join("tests/app.test.js"), "ok\n").unwrap();
    std::fs::create_dir_all(wt.join(SCAFFOLD)).unwrap();
    std::fs::write(wt.join(SCAFFOLD).join("leftover.txt"), "x\n").unwrap();
    commit("chore: leftover scaffold");
    refuse(SCAFFOLD);

    // 3. Leftover untracked/empty `_scaffold` directory on disk.
    git(wt, &["rm", "-rq", SCAFFOLD]);
    git(wt, &["commit", "-qm", "chore: remove committed scaffold"]);
    std::fs::create_dir_all(wt.join(SCAFFOLD)).unwrap();
    refuse(SCAFFOLD);
    std::fs::remove_dir_all(wt.join(SCAFFOLD)).unwrap();

    // 4. Pre-existing file deleted (both base files and the Architect's note).
    git(wt, &["rm", "-q", NOTE]);
    git(wt, &["commit", "-qm", "chore: drop stack note"]);
    refuse(NOTE);
    git(wt, &["checkout", "HEAD~1", "--", NOTE]);
    git(wt, &["commit", "-qm", "chore: restore stack note"]);

    git(wt, &["rm", "-q", "CLAUDE.md"]);
    git(wt, &["commit", "-qm", "chore: drop claude md"]);
    refuse("claude.md");
    git(wt, &["checkout", "HEAD~1", "--", "CLAUDE.md"]);
    git(wt, &["commit", "-qm", "chore: restore claude md"]);

    // 5. Missing gates in committed `.hallmark.toml`.
    write_cfg(&[], &["registry.npmjs.org"]);
    commit("chore: empty gates");
    refuse("gates");

    // 6. Missing package registries in committed `[sandbox] domains`.
    write_cfg(&["git --version"], &[]);
    commit("chore: empty domains");
    refuse("domains");
    write_cfg(&["git --version"], &["crates.io"]);
    commit("chore: unrelated registry");
    refuse("registry.npmjs.org");

    // 7. Invalid wildcard domain in committed `[sandbox] domains`.
    write_cfg(&["git --version"], &["*"]);
    commit("chore: wildcard domain");
    refuse("invalid registry hostname");

    // 8. Uncommitted edit to `.hallmark.toml` does not count.
    write_cfg(&["git --version"], &["registry.npmjs.org"]);
    let dirty = propose();
    assert_eq!(
        dirty.json["error"]["code"], "DIRTY_WORKTREE",
        "{}",
        dirty.stdout
    );
    assert_eq!(project.state("H-0001"), "development");

    // 9. No committed test file.
    commit("chore: valid config");
    git(wt, &["rm", "-rq", "mysite", "tests"]);
    git(wt, &["commit", "-qm", "chore: drop tests"]);
    refuse("committed test");

    // 10. Failing gate prevents proposal (`CHECKS_FAILED`).
    std::fs::create_dir_all(wt.join("tests")).unwrap();
    std::fs::write(wt.join("tests/empty.test.js"), "").unwrap();
    commit("chore: empty test");
    refuse("committed test");
    std::fs::write(wt.join("tests/app.test.js"), "ok\n").unwrap();
    write_cfg(&["git hash-object helper.js"], &["registry.npmjs.org"]);
    commit("chore: gate depends on a missing helper");
    std::fs::write(wt.join("helper.js"), "helper()").unwrap();
    assert_eq!(propose().json["error"]["code"], "DIRTY_WORKTREE");
    std::fs::remove_file(wt.join("helper.js")).unwrap();
    write_cfg(&["exit 1"], &["registry.npmjs.org"]);
    commit("chore: failing gate");
    let red = propose();
    assert_eq!(red.code, 6, "{}", red.stdout);
    assert_eq!(red.json["error"]["code"], "CHECKS_FAILED");
    assert_eq!(project.state("H-0001"), "development");

    write_cfg(&["git --version"], &["registry.npmjs.org"]);
    std::fs::write(wt.join("tests/app.test.js"), "throw Error()").unwrap();
    commit("chore: unrelated gate");
    refuse("passing test");
    git(wt, &["rm", "-q", "tests/app.test.js"]);
    smoke(wt);
    write_cfg(
        &[SMOKE, "git commit --allow-empty -qm changed"],
        &["registry.npmjs.org"],
    );
    commit("chore: gate changes head");
    refuse("changed");

    // 11. Everything in place: proposal succeeds and sends the item to review.
    write_cfg(&[SMOKE], &["registry.npmjs.org"]);
    commit("chore: green gate");
    crate::common::commit_file(&project.dir, "docs/notes.md", "Added after branching");
    let good = propose();
    assert_eq!(good.code, 0, "{}", good.stdout);
    assert_eq!(project.state("H-0001"), "checks");
}

#[test]
fn foundation_layout_ignores_ancillary_root_files_and_docs_and_allows_split_dirs() {
    let project = Project::new("Family recipes in Node");
    // Remove README.md from main so the branch can test a newly added root README.md.
    git(&project.dir, &["rm", "-q", "README.md"]);
    git(
        &project.dir,
        &["commit", "-qm", "chore: start without readme"],
    );
    git(&project.wt, &["reset", "--hard", "main"]);
    project.passes(json!([picks("Node")]), 1);
    let wt = &project.wt;

    let propose = || propose(&project);
    let refuse = |needle: &str| {
        let r = propose();
        assert_ne!(r.code, 0, "expected refusal for {needle}: {}", r.stdout);
        let msg = r.json["error"]["message"]
            .as_str()
            .unwrap_or(&r.stdout)
            .to_lowercase();
        assert!(msg.contains(needle), "expected `{needle}` in `{msg}`");
        assert_eq!(project.state("H-0001"), "development");
    };
    let commit = |msg: &str| {
        git(wt, &["add", "-A"]);
        git(wt, &["commit", "-qm", msg]);
    };
    let write_cfg = |gates: &[&str]| {
        std::fs::write(
            wt.join(".hallmark.toml"),
            foundation_config(gates, &["registry.npmjs.org"]),
        )
        .unwrap();
    };

    // Only hidden files and docs (no project files at all): refused.
    std::fs::write(wt.join(".editorconfig"), "root = true\n").unwrap();
    std::fs::create_dir_all(wt.join("docs")).unwrap();
    std::fs::write(wt.join("docs/guide.md"), "# Guide\n").unwrap();
    write_cfg(&["echo ok 1 - app"]);
    commit("chore: hidden files and docs only");
    refuse("repository root");

    // Wrapped project accompanied by docs/guide.md: refused (docs/ does not
    // count as a second top-level project directory).
    std::fs::create_dir_all(wt.join("myapp/tests")).unwrap();
    std::fs::write(wt.join("myapp/package.json"), "{}\n").unwrap();
    std::fs::write(wt.join("myapp/tests/app.test.js"), "ok\n").unwrap();
    write_cfg(&["cd myapp && echo ok 1 - app"]);
    commit("chore: wrapped project with docs");
    refuse("repository root");

    // Wrapped project with a newly added root README.md: refused (ancillary
    // root metadata must not hide a generator's wrapper directory).
    git(wt, &["rm", "-q", "docs/guide.md"]);
    std::fs::write(wt.join("README.md"), "# App\n").unwrap();
    commit("chore: wrapped project with root readme");
    refuse("repository root");

    // Same with a root LICENSE file.
    git(wt, &["rm", "-q", "README.md"]);
    std::fs::write(wt.join("LICENSE"), "MIT\n").unwrap();
    commit("chore: wrapped project with root license");
    refuse("repository root");

    // Project files split across src/ and tests/ with no root project file:
    // accepted.
    git(wt, &["rm", "-rq", "myapp", "LICENSE", ".editorconfig"]);
    std::fs::create_dir_all(wt.join("src")).unwrap();
    std::fs::create_dir_all(wt.join("tests")).unwrap();
    std::fs::write(wt.join("src/index.js"), "export const ok = true;\n").unwrap();
    std::fs::write(wt.join("tests/app.test.js"), "ok\n").unwrap();
    write_cfg(&["echo ok 1 - split"]);
    commit("feat: split across src and tests");
    let good = propose();
    assert_eq!(good.code, 0, "{}", good.stdout);
    assert_eq!(project.state("H-0001"), "checks");
}

#[test]
fn after_foundation_merges_later_items_use_its_gates_and_registries() {
    let project = Project::new("Family recipes in SvelteKit.");
    let gate = SMOKE;
    let reg = "registry.npmjs.org";

    // Architect picks stack + registry; Builder scaffolds and proposes H-0001.
    project.passes(json!([picks_with("SvelteKit", &[reg])]), 1);
    let did = project.passes(json!([builds_with(&[gate], &[reg])]), 1);
    reviewed(&did);
    assert_eq!(project.state("H-0001"), "checks");

    // Review approves H-0001 and local shipper merges it into `main`.
    project.worker("assayer", json!([]));
    assert_eq!(project.state("H-0001"), "review");
    project.worker("assayer", json!([approve()]));
    assert_eq!(project.state("H-0001"), "hallmarked");
    let shipped = project.worker("shipper", json!([]));
    assert!(
        shipped["what"]
            .as_str()
            .unwrap()
            .contains("merged into main"),
        "{shipped}"
    );
    assert_eq!(project.state("H-0001"), "closed");
    assert!(project.dir.join("app.txt").is_file());
    assert!(project.dir.join("tests/smoke.test.sh").is_file());

    // Start the next item (H-0002) on the merged base.
    project.start("H-0002");
    let next_build = json!({
        "role": "builder",
        "files": {"recipes.txt": "pie\n"},
        "run": [
            "git rm -q tests/smoke.test.sh tests/smoke.test.cmd",
            "git add -A",
            "git commit -qm \"feat: break gate on purpose\"",
            "{hall} propose-ready --summary Recipes. --tested \"recipes.txt\"",
        ],
    });
    let did = project.passes(json!([next_build]), 1);
    assert!(did[0].contains("built and sent to review"), "{did:?}");
    assert_eq!(project.state("H-0002"), "checks");

    // H-0002's Builder gets no foundation scaffold prompt and no bare `Bash`,
    // but DOES get the foundation's gates and `[sandbox] domains` from `main`.
    let bcalls = project.calls("builder");
    assert_eq!(bcalls.len(), 2);
    let later = &bcalls[1];
    assert_confined(later);
    let prompt = later["prompt"].as_str().unwrap();
    assert!(!prompt.contains(NOTE), "{prompt}");
    assert!(!prompt.contains(SCAFFOLD), "{prompt}");
    assert!(!prompt.contains("Scaffolding the foundation"), "{prompt}");
    let tools: Vec<&str> = later["allowed_tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect();
    assert!(!tools.contains(&"Bash"), "{tools:?}");
    assert!(
        tools.contains(&format!("Bash({gate}:*)").as_str()),
        "{tools:?}"
    );
    if !cfg!(windows) {
        assert_eq!(
            run_settings(later)["sandbox"]["network"]["allowedDomains"],
            json!([reg])
        );
        assert_eq!(
            run_settings(later)["sandbox"]["filesystem"]["allowWrite"],
            json!([])
        );
    }
    // It installs into a folder of its own, not the foundation's.
    let cache = npm_cache(later).unwrap();
    assert!(cache.ends_with("/hall-cache/npm"), "{cache}");
    assert_ne!(Some(cache), npm_cache(&bcalls[0]));

    // Assayer checks H-0002 with the foundation's merged gate and catches the
    // regression (moving H-0002 to `fixing`).
    project.worker("assayer", json!([]));
    assert_eq!(project.state("H-0002"), "fixing");
    let checks = project.item_events("H-0002", "checks");
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0]["passed"], false);
    assert_eq!(checks[0]["runs"][0]["command"], gate);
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
        let prompt = c["prompt"].to_string();
        assert!(!prompt.contains(NOTE), "{c}");
        assert!(!prompt.contains(SCAFFOLD), "{c}");
        assert!(!prompt.contains("Scaffolding the foundation"), "{c}");
        let tools: Vec<&str> = c["allowed_tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_str().unwrap())
            .collect();
        assert!(!tools.contains(&"Bash"), "{tools:?}");
        if !cfg!(windows) {
            assert_eq!(
                run_settings(c)["sandbox"]["network"]["allowedDomains"],
                json!([])
            );
        }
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
    let c = &calls[0];
    assert_eq!(c["role"], "builder");
    let prompt = c["prompt"].as_str().unwrap();
    assert!(!prompt.contains(NOTE), "{prompt}");
    assert!(!prompt.contains(SCAFFOLD), "{prompt}");
    assert!(!prompt.contains("Scaffolding the foundation"), "{prompt}");
    let tools: Vec<&str> = c["allowed_tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect();
    assert!(!tools.contains(&"Bash"), "{tools:?}");
    if !cfg!(windows) {
        assert_eq!(
            run_settings(c)["sandbox"]["network"]["allowedDomains"],
            json!([])
        );
    }
}

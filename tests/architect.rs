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
    let caches = if domains.contains(&"registry.npmjs.org") {
        format!(
            "allow_write = [\"~/.npm\"]\nallow_read = {}\n",
            allow_read_with(&["~/.npm"])
        )
    } else {
        String::new()
    };
    format!(
        "base = \"main\"\nbuilder = true\ngates = [{g}]\n\n\
         [budget]\nper_item = \"2M\"\n\n\
         [sandbox]\ndomains = [{d}]\n{caches}"
    )
}

/// The default `allow_read` and `more`, as TOML.
fn allow_read_with(more: &[&str]) -> Value {
    let mut all = hallmark::config::Sandbox::default().allow_read;
    all.extend(more.iter().map(|p| p.to_string()));
    json!(all)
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
            "{hall} propose-ready --allow-foundation-gates --summary Set-up. --tested \"it starts and tests pass\"",
        ],
    })
}

fn builds() -> Value {
    builds_with(&[SMOKE], &["registry.npmjs.org"])
}

/// What the pass that ran `builds*` did. No Builder is confined on Windows,
/// so there the foundation is held and a person passes the flag.
fn reviewed(project: &Project, did: &[String]) {
    if !cfg!(windows) {
        assert!(did[0].contains("built and sent to review"), "{did:?}");
        return;
    }
    assert!(did[0].contains("held"), "{did:?}");
    ok(project.env.hall(
        &project.wt,
        &[
            "propose-ready",
            "--allow-foundation-gates",
            "--summary",
            "Set-up.",
            "--tested",
            "it starts and tests pass",
        ],
    ));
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
    reviewed(&project, &did);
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
    assert!(tools.contains(&"Bash"), "{tools:?}");
    if !cfg!(windows) {
        assert!(prompt.contains("--allow-foundation-gates"));
        assert_eq!(
            run_settings(bcall)["sandbox"]["network"]["allowedDomains"],
            json!(["registry.npmjs.org"])
        );
        let files = &run_settings(bcall)["sandbox"]["filesystem"];
        for list in ["allowWrite", "allowRead"] {
            let paths = files[list].as_array().unwrap();
            assert!(paths.contains(&json!("~/.npm")), "{list}: {files}");
        }
        assert!(prompt.contains("allow_write = [\"~/.npm\"]"), "{prompt}");
    }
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
        let args = [
            "propose-ready",
            "--allow-foundation-gates",
            "--summary",
            "App",
            "--tested",
            "smoke",
        ];
        ok(project.env.hall(wt, &args));
    }
}

#[test]
fn gates_never_run_at_a_commit_other_than_the_inspected_one() {
    let project = Project::new("Family recipes");
    project.passes(json!([picks_with("No dependencies", &[])]), 1);
    let wt = &project.wt;
    crate::common::commit_file(wt, "Makefile", "all:");
    crate::common::commit_file(wt, "tests/smoke.test.txt", "x");
    let cfg = foundation_config(&["echo ran > marker"], &[]);
    crate::common::commit_file(wt, ".hallmark.toml", &cfg);
    let inspected = git(wt, &["rev-parse", "HEAD"]);
    // Another session commits after the consent was given.
    crate::common::commit_file(wt, "other", "changed");

    let repo = hallmark::repo::Repo::discover(wt).unwrap();
    let item = repo.hall.load_item(hallmark::item::ItemId(1)).unwrap();
    let e = hallmark::architect::check_foundation(&repo, &item, true, Some(&inspected));
    let message = e.unwrap_err().message;
    assert!(
        message.contains("before its foundation gates ran"),
        "{message}"
    );
    assert!(!wt.join("marker").exists());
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
            for list in ["allowWrite", "allowRead"] {
                let paths = files[list].as_array().unwrap();
                for cache in ["~/.cargo/registry", "~/.cargo/git"] {
                    assert!(paths.contains(&json!(cache)), "{list}: {files}");
                }
            }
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

#[test]
fn foundation_registries_require_consent_for_codex() {
    for primary in [true, false] {
        let project = Project::new("Family recipes");
        project.passes(json!([picks("Node")]), 1);
        let config = if primary {
            "roles.build.engine = 'codex'"
        } else {
            "roles.build.fallback = ['codex:gpt-5']"
        };
        std::fs::write(
            project.dir.join(".hallmark.toml"),
            format!("base = 'main'\nbuilder = true\n{config}\n"),
        )
        .unwrap();
        let steps = json!([
            {"role": "builder", "fail": "rate_limit"},
            {"role": "builder", "result": "Unexpected fallback"}
        ]);
        project.passes(steps, 1);
        if primary {
            assert!(project.calls("builder").is_empty());
            let held = &project.events("held")[0];
            let reason = held["reason"].as_str().unwrap();
            assert!(reason.contains("allow_codex_foundation"));
        } else {
            assert_eq!(project.calls("builder").len(), 1);
        }
    }
}

#[test]
fn foundation_gate_authorization_follows_each_builder_attempt() {
    let confined = !cfg!(windows);
    let fallback = "roles.build.fallback = ['codex:gpt-5']";
    for (config, expected) in [
        ("sandbox.mode = \"off\"", vec![false]),
        (fallback, vec![confined, false]),
        (
            "roles.build.engine = 'codex'\nroles.build.fallback = ['claude:sonnet']",
            vec![false, confined],
        ),
    ] {
        let project = Project::new("Family recipes");
        project.passes(json!([picks("Node")]), 1);
        std::fs::write(
            project.dir.join(".hallmark.toml"),
            format!(
                "base = 'main'\nbuilder = true\nsandbox.allow_codex_foundation = true\n{config}\n"
            ),
        )
        .unwrap();
        let mut steps = vec![];
        if expected.len() > 1 {
            steps.push(json!({"role": "builder", "fail": "rate_limit"}));
        }
        steps.push(json!({"role": "builder", "result": "Not yet."}));
        project.passes(json!(steps), 1);
        let calls = project.calls("builder");
        assert_eq!(calls.len(), expected.len(), "{config}");
        for (call, authorize) in calls.iter().zip(expected) {
            let prompt = call["prompt"].as_str().unwrap();
            assert!(prompt.contains("## Scaffolding the foundation"));
            assert_eq!(prompt.contains("--allow-foundation-gates"), authorize);
        }
    }
}

/// An engine that runs `hall` itself, unmediated, is held for a person too.
#[test]
fn a_custom_engines_foundation_waits_for_a_person() {
    let project = Project::new("Family recipes");
    project.passes(json!([picks("Node")]), 1);
    let custom = "base = 'main'\nbuilder = true\nroles.build.engine = 'mine'\n\n\
                  [engines.custom.mine]\ncommand = 'mine'\n";
    std::fs::write(project.dir.join(".hallmark.toml"), custom).unwrap();
    let mut build = builds_with(&[SMOKE], &["registry.npmjs.org"]);
    build["run"][2] = json!("{hall} propose-ready --summary Set-up. --tested \"it starts\"");

    let did = project.passes(json!([build]), 2);

    assert!(did[0].contains("held"), "{did:?}");
    assert_eq!(project.calls("builder").len(), 1);
    assert!(project.events("run_failed").is_empty());
    assert_eq!(project.events("held")[0]["kind"], "other");
}

#[test]
fn foundation_gates_require_explicit_consent_on_the_host() {
    let project = Project::new("Family recipes");
    project.passes(json!([picks("Node")]), 1);
    let settings = project.dir.join(".hallmark.toml");
    let base = std::fs::read_to_string(&settings).unwrap();
    let config = "roles.build.engine = 'codex'\nsandbox.allow_codex_foundation = true";
    std::fs::write(settings, format!("{config}\n{base}")).unwrap();
    let cfg = foundation_config(&[SMOKE, "echo ran > marker"], &["registry.npmjs.org"]);
    let build = json!({
        "role": "builder",
        "files": {
            "app.js": "main()",
            "package.json": "{}",
            "tests/smoke.test.sh": SMOKE_SCRIPT,
            "tests/smoke.test.cmd": SMOKE_CMD,
            ".hallmark.toml": format!("gates_timeout = \"0s\"\n{cfg}"),
        },
        "structured": {
            "complete": true, "summary": "feat: scaffold $(Get-Date)", "tested": "test", "ask": false,
            "files": ["app.js", "package.json", "tests/smoke.test.sh", "tests/smoke.test.cmd", ".hallmark.toml"]
        }
    });
    let did = project.passes(json!([build]), 2);
    assert!(did[0].contains("--allow-foundation-gates"), "{did:?}");
    assert!(did[1].contains("idle"), "{did:?}");
    assert_eq!(project.calls("builder").len(), 1);
    assert!(project.events("run_failed").is_empty());
    let held = &project.events("held")[0];
    assert_eq!(held["kind"], "other");
    let reason = held["reason"].as_str().unwrap();
    assert!(reason.contains("Inspect"));
    assert!(reason.contains("hall propose-ready H-0001 --allow-foundation-gates"));
    let wt = &project.wt;
    assert_eq!(git(wt, &["show", "HEAD:app.js"]), "main()");
    assert!(!wt.join("marker").exists(), "{did:?}");
    assert_eq!(project.state("H-0001"), "development");

    // A plain CLI call must not authorize the same gate either.
    let args = ["propose-ready", "--summary", "App", "--tested", "test"];
    let r = project.env.hall(wt, &args);
    assert!(!wt.join("marker").exists());
    assert_eq!(r.json["error"]["code"], "GATE_DENIED");
    assert_eq!(project.state("H-0001"), "development");
    let head = git(wt, &["rev-parse", "HEAD"]);
    let command = reason.split_once("run hall ").unwrap().1;
    assert!(!command.contains("$(Get-Date)"));
    let args: Vec<_> = command.split_whitespace().collect();
    assert!(args.contains(&head.as_str()));
    crate::common::commit_file(wt, "other", "changed");
    assert_ne!(project.env.hall(wt, &args).code, 0);
    assert!(!wt.join("marker").exists());
    git(wt, &["reset", "--hard", &head]);
    ok(project.env.hall(wt, &args));
    assert!(wt.join("marker").exists());
    assert_eq!(
        project.events("proposed_ready")[0]["summary"],
        "feat: scaffold $(Get-Date)"
    );
    assert_ne!(project.state("H-0001"), "development");
}

#[test]
fn a_foundation_is_refused_without_the_stacks_package_cache() {
    let project = Project::new("Family recipes");
    project.passes(json!([picks("Node")]), 1);
    let wt = &project.wt;
    crate::common::commit_file(wt, "package.json", "{}");
    crate::common::commit_file(wt, "app.test.js", "test()");
    let cfg = foundation_config(&["git --version"], &["registry.npmjs.org"]);
    let both = format!("allow_read = {}", allow_read_with(&["~/.npm"]));
    for (from, to, needle) in [
        (
            both.as_str(),
            format!("allow_read = {}", allow_read_with(&[])),
            "`~/.npm`",
        ),
        ("allow_write = [\"~/.npm\"]\n", String::new(), "`~/.npm`"),
        (
            both.as_str(),
            "allow_read = [\"~/.npm\"]".into(),
            "`~/.cargo/bin`",
        ),
    ] {
        assert!(cfg.contains(from), "{cfg}");
        crate::common::commit_file(wt, ".hallmark.toml", &cfg.replace(from, &to));
        let args = ["propose-ready", "--summary", "App", "--tested", "test"];
        let r = project.env.hall(wt, &args);
        let message = r.json["error"]["message"].as_str().unwrap();
        assert!(message.contains(needle), "{message}");
    }
}

#[test]
fn a_held_builder_is_not_told_the_consent_command() {
    let project = Project::new("Family recipes");
    project.passes(json!([picks("Node")]), 1);
    let wt = &project.wt;
    crate::common::commit_file(wt, "package.json", "{}");
    crate::common::commit_file(wt, "app.test.js", "test()");
    let cfg = foundation_config(&["git --version"], &["registry.npmjs.org"]);
    crate::common::commit_file(wt, ".hallmark.toml", &cfg);
    for changed in [true, false] {
        let out = project
            .env
            .cmd(wt)
            .env("HALL_ACTOR", "builder")
            .env("HALL_HEADLESS", "1")
            .env_remove("HALL_FOUNDATION_GATES")
            .args(["propose-ready", "--summary", "App", "--tested", "test"])
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(out.status.success(), "{text}");
        assert!(!text.contains("--allow-foundation-gates"), "{text}");
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["changed"], changed, "{text}");
        let note = v["note"].as_str().unwrap();
        assert!(note.contains("held for a person"), "{text}");
    }
    assert_eq!(project.events("held").len(), 1);
}

/// The Builder's `hall propose-ready` can't read the main checkout, so it
/// loads the worktree's config: the run's own `allow_read` still counts.
#[test]
fn a_shorter_allow_read_holds_when_the_main_config_is_unreadable() {
    let project = Project::new("Family recipes");
    project.passes(json!([picks("Node")]), 1);
    let settings = project.dir.join(".hallmark.toml");
    let short = "base = 'main'\nbuilder = true\nsandbox.allow_read = ['~/.cargo/bin']\n";
    std::fs::write(&settings, short).unwrap();
    let cfg = foundation_config(&[SMOKE], &["registry.npmjs.org"]).replace(
        &format!("allow_read = {}", allow_read_with(&["~/.npm"])),
        "allow_read = ['~/.cargo/bin', '~/.npm']",
    );
    project.passes(json!([{"role": "builder", "result": "Not yet."}]), 1);
    let wt = &project.wt;
    crate::common::commit_file(wt, "package.json", "{}");
    crate::common::commit_file(wt, "app.test.js", "test()");
    crate::common::commit_file(wt, ".hallmark.toml", &cfg);
    smoke(wt);
    std::fs::remove_file(settings).unwrap();

    ok(project.env.hall(
        wt,
        &[
            "propose-ready",
            "--allow-foundation-gates",
            "--summary",
            "App",
            "--tested",
            "test",
        ],
    ));
}

#[test]
fn foundation_person_uses_the_current_main_allow_read() {
    let project = Project::new("Family recipes");
    project.passes(
        json!([picks("Node"), {"role": "builder", "result": "Not yet."}]),
        2,
    );
    let cfg = foundation_config(&[SMOKE], &["registry.npmjs.org"]).replace(
        &format!("allow_read = {}", allow_read_with(&["~/.npm"])),
        "allow_read = ['~/.cargo/bin', '~/.npm']\ndeny_read = ['~/.sdkman']",
    );
    std::fs::write(project.dir.join(".hallmark.toml"), &cfg).unwrap();
    let wt = &project.wt;
    crate::common::commit_file(wt, "package.json", "{}");
    crate::common::commit_file(wt, ".hallmark.toml", &cfg);
    smoke(wt);
    ok(project.env.hall(
        wt,
        &[
            "propose-ready",
            "--allow-foundation-gates",
            "--summary",
            "App",
            "--tested",
            "test",
        ],
    ));
}

/// A Builder with no sandbox isn't told to pass the flag: it waits for a
/// person, who is offered the command with the Builder's own words.
#[test]
fn an_unconfined_builders_foundation_waits_for_a_person() {
    let project = Project::new("Family recipes");
    project.passes(json!([picks("Node")]), 1);
    let off = "base = 'main'\nbuilder = true\nsandbox.mode = 'off'\n";
    std::fs::write(project.dir.join(".hallmark.toml"), off).unwrap();
    let mut build = builds_with(&[SMOKE], &["registry.npmjs.org"]);
    // The flag is ignored from this Builder, and a repeat changes nothing.
    let propose = "{hall} propose-ready --allow-foundation-gates --summary Set-up. \
                   --tested \"it's up\"";
    build["run"][2] = json!(propose);
    build["run"].as_array_mut().unwrap().push(json!(propose));

    let did = project.passes(json!([build]), 2);

    assert!(did[0].contains("held"), "{did:?}");
    assert!(did[1].contains("idle"), "{did:?}");
    assert_eq!(project.calls("builder").len(), 1);
    assert!(project.events("run_failed").is_empty());
    assert_eq!(project.state("H-0001"), "development");
    assert_eq!(project.events("held").len(), 1);
    let head = git(&project.wt, &["rev-parse", "HEAD"]);
    let command =
        format!("hall propose-ready H-0001 --allow-foundation-gates --foundation-head {head}");
    let inbox = ok(project.env.hall(&project.dir, &["inbox"]));
    assert_eq!(inbox["entries"][0]["answer_with"][0], command, "{inbox}");
    let status = ok(project.env.hall(&project.dir, &["status", "H-0001"]));
    let first = &status["now"]["actions"][0]["command"];
    assert_eq!(*first, command, "{status}");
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
        ok(project.env.hall(
            wt,
            &[
                "propose-ready",
                "--allow-foundation-gates",
                "--summary",
                "App",
                "--tested",
                "smoke",
            ],
        ));
    }
}

#[test]
fn foundation_propose_ready_checks_scaffold_layout_files_config_and_tests() {
    let project = Project::new("Family recipes in SvelteKit");
    project.passes(json!([picks("SvelteKit")]), 1);
    let wt = &project.wt;

    let propose = || {
        project.env.hall(
            wt,
            &[
                "propose-ready",
                "--allow-foundation-gates",
                "--summary",
                "Scaffolded the stack.",
                "--tested",
                "it starts and tests pass",
            ],
        )
    };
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

    let propose = || {
        project.env.hall(
            wt,
            &[
                "propose-ready",
                "--allow-foundation-gates",
                "--summary",
                "Scaffolded the stack.",
                "--tested",
                "it starts and tests pass",
            ],
        )
    };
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
    reviewed(&project, &did);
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
            json!(["~/.npm"])
        );
    }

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

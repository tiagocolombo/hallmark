//! Integration tests for multi-provider engines, direct API keys,
//! `hall explain`, `hall mcp`, harness setup, git hooks, and `hall doctor --factory`.

use std::fs;
use std::io::Write;
use std::process::Stdio;

use crate::common::{Env, git};

#[test]
fn engines_list_and_key_management_work_and_mask_secrets() {
    let env = Env::initialized();

    let r = env.hall(&env.repo, &["engines"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let engines = r.json["engines"].as_array().unwrap();
    for expected in [
        "claude",
        "antigravity",
        "codex",
        "gemini",
        "opencode",
        "openai",
        "openrouter",
        "ollama",
    ] {
        assert!(
            engines.iter().any(|e| e["name"] == expected),
            "missing engine {expected}: {}",
            r.stdout
        );
    }

    let set = env.hall(
        &env.repo,
        &[
            "engines",
            "key",
            "set",
            "openrouter",
            "--value",
            "sk-or-v1-secret-1234567890",
        ],
    );
    assert_eq!(set.code, 0, "{}", set.stdout);
    assert!(
        !set.stdout.contains("sk-or-v1-secret-1234567890"),
        "raw key leaked"
    );
    assert!(set.stdout.contains("sk-o…7890"), "{}", set.stdout);

    let list = env.hall(&env.repo, &["engines", "key", "list"]);
    assert_eq!(list.code, 0, "{}", list.stdout);
    assert!(!list.stdout.contains("sk-or-v1-secret-1234567890"));
    assert!(
        list.json["keys"]
            .as_array()
            .unwrap()
            .iter()
            .any(|k| k["provider"] == "openrouter" && k["source"] == "store")
    );

    let unset = env.hall(&env.repo, &["engines", "key", "unset", "openrouter"]);
    assert_eq!(unset.code, 0, "{}", unset.stdout);
    let after = env.hall(&env.repo, &["engines", "key", "list"]);
    assert!(after.json["keys"].as_array().is_none_or(|a| {
        !a.iter()
            .any(|k| k["provider"] == "openrouter" && k["source"] == "store")
    }));
}

#[test]
fn explain_previews_resolved_role_routing_and_prompt() {
    let env = Env::initialized();
    fs::write(
        env.repo.join(".hallmark.toml"),
        r#"
base = "main"
gates = ["true"]

[engines]
vendor = "google"
fallback = ["openai:gpt-5"]

[roles.review]
engine = "codex"
model = "gpt-5"
effort = "high"
timeout = "15m"
"#,
    )
    .unwrap();

    let r = env.hall(&env.repo, &["explain", "reviewer", "--prompt"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["engine"], "codex");
    assert_eq!(r.json["model"], "gpt-5");
    assert_eq!(r.json["effort"], "high");
    assert_eq!(r.json["timeout_secs"], 900);
    assert_eq!(r.json["access"], "read");
    assert!(
        r.json["system_prompt"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
    );

    // Override engine/model on the CLI without editing config.
    let ov = env.hall(
        &env.repo,
        &[
            "explain",
            "librarian",
            "--model",
            "openrouter:deepseek/deepseek-r1",
        ],
    );
    assert_eq!(ov.code, 0, "{}", ov.stdout);
    assert_eq!(ov.json["engine"], "openrouter");
    assert_eq!(ov.json["model"], "deepseek/deepseek-r1");
}

#[test]
fn setup_harnesses_and_mcp_server_work() {
    let env = Env::initialized();

    let agy = env.hall(&env.repo, &["setup", "antigravity"]);
    assert_eq!(agy.code, 0, "{}", agy.stdout);
    let agy_hooks = env.repo.join(".agents/hooks.json");
    assert!(agy_hooks.is_file());
    assert!(
        fs::read_to_string(&agy_hooks)
            .unwrap()
            .contains("hook pre-tool-use")
    );

    let mcp_setup = env.hall(&env.repo, &["setup", "mcp"]);
    assert_eq!(mcp_setup.code, 0, "{}", mcp_setup.stdout);
    let mcp_json = env.repo.join(".mcp.json");
    assert!(mcp_json.is_file());
    assert!(fs::read_to_string(&mcp_json).unwrap().contains("\"mcp\""));

    let list = env.hall(&env.repo, &["mcp", "--list"]);
    assert_eq!(list.code, 0, "{}", list.stdout);
    assert!(
        list.json["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "hall_status")
    );

    // Drive `hall mcp` over real stdio JSON-RPC.
    let mut child = env
        .std_cmd(&env.repo)
        .args(["mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{}}}}"#
        )
        .unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"hall_status","arguments":{{}}}}}}"#
        )
        .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<serde_json::Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2, "{stdout}");
    assert_eq!(lines[0]["result"]["serverInfo"]["name"], "hallmark");
    assert_eq!(lines[1]["result"]["isError"], false);
}

#[test]
fn git_hooks_install_respect_managers_and_gate_commits_and_pushes() {
    let env = Env::initialized();

    // Hook manager detection: husky keeps core.hooksPath untouched.
    let husky = env.repo.join(".husky");
    fs::create_dir(&husky).unwrap();
    let r = env.hall(&env.repo, &["setup", "git-hooks"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(r.stdout.contains("husky"), "{}", r.stdout);
    fs::remove_dir(&husky).unwrap();

    // Plain repo installs stubs and sets core.hooksPath.
    let r = env.hall(&env.repo, &["setup", "git-hooks"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["target"], "git-hooks");

    // Pre-commit blocks non-free code edits outside an item's worktree.
    fs::write(env.repo.join("app.rs"), "fn main() {}\n").unwrap();
    git(&env.repo, &["add", "app.rs"]);
    let gate = env.hall(&env.repo, &["hook", "git-pre-commit"]);
    assert_eq!(gate.code, 5, "expected GATE_DENIED: {}", gate.stdout);
    assert_eq!(gate.json["error"]["code"], "GATE_DENIED");
    git(&env.repo, &["reset", "-q", "HEAD", "app.rs"]);
    fs::remove_file(env.repo.join("app.rs")).unwrap();

    // Create an item; git-post-commit records commits and git-pre-push blocks unhallmarked pushes.
    let new = env.hall(&env.repo, &["new", "--no-split", "--title", "Add feature"]);
    assert_eq!(new.code, 0, "{}", new.stdout);
    let id = new.json["id"].as_str().unwrap().to_string();
    let wt = std::path::PathBuf::from(new.json["worktree"].as_str().unwrap());
    let branch = new.json["branch"].as_str().unwrap().to_string();

    fs::write(wt.join("feat.rs"), "pub fn f() {}\n").unwrap();
    git(&wt, &["add", "feat.rs"]);
    // Commit with --no-verify so the hook is tested directly via `hall hook` below.
    git(&wt, &["commit", "-q", "--no-verify", "-m", "add feat"]);
    let sha = String::from_utf8_lossy(
        &std::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&wt)
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string();

    let post = env.hall(&wt, &["hook", "git-post-commit"]);
    assert_eq!(post.code, 0, "{}", post.stdout);
    let log = env.hall(&wt, &["log", &id, "--kind", "commit"]);
    assert_eq!(log.code, 0, "{}", log.stdout);
    assert!(log.stdout.contains(&sha), "{}", log.stdout);

    // Pre-push refuses unhallmarked commit on item branch.
    let mut pre_push = env
        .std_cmd(&wt)
        .args(["hook", "git-pre-push"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        pre_push.stdin.take().unwrap(),
        "refs/heads/{branch} {sha} refs/heads/{branch} 0000000000000000000000000000000000000000"
    )
    .unwrap();
    let out = pre_push.wait_with_output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(5),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn antigravity_pre_tool_use_hook_denies_with_agy_format() {
    let env = Env::initialized();
    let mut child = env
        .std_cmd(&env.repo)
        .args(["hook", "pre-tool-use"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let payload = serde_json::json!({
        "hookEventName": "PreToolUse",
        "conversationId": "agy-conv-1",
        "cwd": env.repo.to_string_lossy(),
        "toolCall": {
            "name": "write_file",
            "args": { "Path": env.repo.join("src/main.rs").to_string_lossy() }
        }
    });
    write!(child.stdin.take().unwrap(), "{payload}").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["decision"], "deny", "{v}");
    assert!(v["reason"].as_str().is_some_and(|r| r.contains("NO_ITEM")));
}

#[test]
fn doctor_factory_audits_nine_rows_and_detects_plaintext_secrets() {
    let env = Env::initialized();
    fs::write(
        env.repo.join(".hallmark.toml"),
        "base = \"main\"\ngates = [\"true\"]\n",
    )
    .unwrap();
    git(&env.repo, &["add", ".hallmark.toml"]);
    git(&env.repo, &["commit", "-q", "-m", "add gate"]);

    let r = env.hall(&env.repo, &["doctor", "--factory", "--fresh-copy"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let factory = &r.json["factory"];
    assert_eq!(factory["total"], 9, "{}", r.stdout);
    assert_eq!(factory["ready"], true, "{}", r.stdout);
    let rows = factory["rows"].as_array().unwrap();
    let fresh = rows.iter().find(|x| x["row"] == "fresh-copy").unwrap();
    assert_eq!(fresh["status"], "pass", "{fresh}");

    // Plant a plain-text API key in .mcp.json and verify `tools` row fails.
    fs::write(
        env.repo.join(".mcp.json"),
        r#"{"mcpServers":{"x":{"env":{"KEY":"sk-ant-leaked-secret-value"}}}}"#,
    )
    .unwrap();
    let bad = env.hall(&env.repo, &["doctor", "--factory"]);
    let tools = bad.json["factory"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["row"] == "tools")
        .unwrap();
    assert_eq!(tools["status"], "fail", "{tools}");
    assert_eq!(bad.json["factory"]["ready"], false);
}

#[test]
fn cross_provider_fallback_retries_on_another_engine_when_rate_limited() {
    let env = Env::initialized();
    fs::write(
        env.repo.join(".hallmark.toml"),
        r#"
base = "main"
gates = ["true"]

[engines]
fallback = ["antigravity:gemini-4-carbon-high"]
"#,
    )
    .unwrap();
    git(&env.repo, &["add", ".hallmark.toml"]);
    git(&env.repo, &["commit", "-q", "-m", "add fallback"]);

    let new = env.hall(
        &env.repo,
        &["new", "--no-split", "--title", "Fallback test"],
    );
    assert_eq!(new.code, 0, "{}", new.stdout);
    let id = new.json["id"].as_str().unwrap().to_string();
    let wt = std::path::PathBuf::from(new.json["worktree"].as_str().unwrap());

    fs::write(wt.join("ok.txt"), "hello\n").unwrap();
    git(&wt, &["add", "ok.txt"]);
    git(&wt, &["commit", "-q", "-m", "add ok.txt"]);
    let ready = env.hall(&wt, &["ready", &id]);
    assert_eq!(ready.code, 0, "{}", ready.stdout);

    // First reviewer run hits Claude rate limit; cross-provider fallback retries
    // on antigravity:gemini-4-carbon-high and approves.
    let script = env.script(serde_json::json!([
        {"role": "reviewer", "fail": "rate_limit"},
        {
            "role": "reviewer",
            "model": "gemini-4-carbon-high",
            "structured": {
                "summary": "Approved by fallback engine.",
                "findings": []
            }
        }
    ]));
    // Pass 1 runs checks (checks -> review); Pass 2 runs the review with fallback (review -> hallmarked).
    for _ in 0..2 {
        let run = env.hall_fake(
            &env.repo,
            &script,
            &["daemon", "run", "--once", "--only", "assayer"],
        );
        assert_eq!(run.code, 0, "{}", run.stdout);
    }

    let status = env.hall(&env.repo, &["status", &id]);
    assert_eq!(status.code, 0, "{}", status.stdout);
    assert_eq!(status.json["state"], "hallmarked", "{}", status.stdout);

    // Inspect recorded runner calls: first on claude (engine omitted), second on antigravity.
    let calls = fs::read_to_string(script.with_extension("calls.jsonl")).unwrap();
    let reqs: Vec<serde_json::Value> = calls
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(reqs.len(), 2, "{calls}");
    assert!(reqs[0].get("engine").is_none());
    assert_eq!(reqs[1]["engine"], "antigravity");
    assert_eq!(reqs[1]["model"], "gemini-4-carbon-high");
}

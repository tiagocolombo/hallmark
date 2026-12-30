//! Hallmark in the other coding tools (ADR 0108): their hooks' protocols,
//! `hall setup <engine>`, and what `hall doctor` and the web app say.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde_json::{Value, json};

use crate::common::{Env, p};

/// `hall hook <event>` with `input` on stdin; None when it prints nothing.
fn hook(env: &Env, args: &[&str], input: Value, vars: &[(&str, &str)]) -> Option<Value> {
    let mut child = env
        .std_cmd(&env.root)
        .arg("hook")
        .args(args)
        .envs(vars.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // A hook that is off doesn't read its input.
    let _ = write!(child.stdin.take().unwrap(), "{input}");
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{args:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    (!text.trim().is_empty()).then(|| serde_json::from_str(&text).unwrap())
}

/// Every engine's edit and shell calls, as its own hooks send them.
fn calls(dir: &Path) -> Vec<(&'static str, Value, Value)> {
    let (d, file) = (p(dir), p(&dir.join("src/main.rs")));
    let agy = |name: &str, args: Value| {
        json!({ "conversationId": "s", "workspacePaths": [d], "stepIdx": 1,
        "toolCall": { "name": name, "args": args } })
    };
    let snake = |name: &str, args: Value| json!({ "session_id": "s", "cwd": d, "tool_name": name, "tool_input": args });
    let push = "git push origin HEAD";
    vec![
        (
            "antigravity",
            agy("write_to_file", json!({ "TargetFile": file })),
            agy("run_command", json!({ "CommandLine": push, "Cwd": d })),
        ),
        (
            "gemini",
            snake("replace", json!({ "file_path": file })),
            snake("run_shell_command", json!({ "command": push })),
        ),
        (
            "codex",
            snake(
                "apply_patch",
                json!({ "command": "*** Begin Patch\n*** Add File: src/main.rs\n+x\n*** End Patch" }),
            ),
            snake("Bash", json!({ "command": push })),
        ),
        (
            "opencode",
            snake("write", json!({ "filePath": file })),
            snake("bash", json!({ "command": push, "workdir": d })),
        ),
    ]
}

#[test]
fn hook_schema_describes_each_reply_shape() {
    let env = Env::new();
    let schema = env.hall(&env.repo, &["schema", "hook"]);
    for key in [
        "hookSpecificOutput",
        "injectSteps",
        "ephemeralMessage",
        "decision",
        "context",
    ] {
        assert!(schema.stdout.contains(key), "missing {key}");
    }
}

#[test]
fn malformed_sections_are_never_replaced() {
    let env = Env::initialized();
    let start = "<!-- hallmark:start -->";
    let end = "<!-- hallmark:end -->";
    for (file, args) in [
        (env.repo.join("GEMINI.md"), vec!["init"]),
        (
            env.root.join("engines/.codex/AGENTS.md"),
            vec!["setup", "codex"],
        ),
    ] {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        for text in [
            format!("{start}\nmy rules"),
            format!("{end}\nmy rules"),
            format!("{end}\nmy rules\n{start}"),
            format!("{start}{end}my rules{start}{end}"),
        ] {
            fs::write(&file, &text).unwrap();
            for _ in 0..2 {
                assert_ne!(env.hall(&env.repo, &args).code, 0);
                assert_eq!(fs::read_to_string(&file).unwrap(), text);
            }
        }
    }
}

#[test]
fn shared_skill_conflicts_preserve_user_files() {
    let env = Env::initialized();
    for (engine, root) in [("codex", ".codex"), ("opencode", ".config/opencode")] {
        let file = env
            .root
            .join("engines")
            .join(root)
            .join("skills/principal-review/SKILL.md");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "personal reviewer").unwrap();
        assert_ne!(env.hall(&env.repo, &["setup", engine]).code, 0);
        assert_eq!(fs::read_to_string(file).unwrap(), "personal reviewer");
    }
}

#[test]
fn antigravity_uses_the_target_workspace_even_with_cwd() {
    let a = Env::initialized();
    let b = Env::initialized();
    let (_, wt) = a.new_item("first");
    let input = json!({"conversationId":"two", "cwd":p(&wt), "workspacePaths":[p(&wt),p(&b.repo)],
        "toolCall":{"name":"write_file","args":{"Path":p(&b.repo.join("x.rs"))}}});
    let result = hook(&a, &["PreToolUse"], input, &[]).unwrap();
    assert_eq!(result["decision"], "deny");
    assert!(result["reason"].as_str().unwrap().contains("NO_ITEM"));
}

#[cfg(unix)]
#[test]
fn links_inside_the_checkout_are_followed() {
    use std::os::unix::fs::symlink;
    // With the file already there, and with the link made first.
    for existing in [true, false] {
        let env = Env::new();
        let shared = env.repo.join("AGENTS.md");
        let link = env.repo.join("CLAUDE.md");
        let _ = fs::remove_file(&shared);
        let _ = fs::remove_file(&link);
        if existing {
            fs::write(&shared, "Mine.\n").unwrap();
        }
        symlink("AGENTS.md", &link).unwrap();
        fs::create_dir(env.repo.join("agents")).unwrap();
        symlink("agents", env.repo.join(".agents")).unwrap();

        let out = env.hall(&env.repo, &["init"]);
        assert_eq!(out.code, 0, "{}", out.stdout);
        assert!(link.symlink_metadata().unwrap().is_symlink());
        let text = fs::read_to_string(&shared).unwrap();
        assert_eq!(text.matches("## Hallmark").count(), 1, "{text}");
        assert_eq!(text.starts_with("Mine."), existing);
        let created = out.json["created"].as_array().unwrap();
        assert!(created.contains(&json!("AGENTS.md")), "{created:?}");
        assert!(!created.contains(&json!("CLAUDE.md")), "{created:?}");
        assert_eq!(env.hall(&env.repo, &["init"]).code, 0);
        let out = env.hall(&env.repo, &["setup", "antigravity"]);
        assert_eq!(out.code, 0, "{}", out.stdout);
    }
}

#[cfg(unix)]
#[test]
fn setup_respects_external_links_and_marketplace_files() {
    use std::os::unix::fs::symlink;
    let env = Env::initialized();
    let market = env.home.join("claude-plugin");
    let plugin = market.join("plugins/hallmark");
    fs::create_dir_all(&plugin).unwrap();
    let shared = env.root.join("shared");
    fs::create_dir(&shared).unwrap();
    fs::write(shared.join("mine"), "private").unwrap();
    fs::write(market.join("other"), "unrelated").unwrap();
    symlink(&shared, plugin.join("linked")).unwrap();
    env.hall(&env.repo, &["setup", "claude"]);
    assert!(market.join("other").is_file());
    assert!(plugin.join("linked/mine").is_file());

    let file = env.repo.join("GEMINI.md");
    fs::remove_file(&file).unwrap();
    symlink(shared.join("mine"), file).unwrap();
    assert_ne!(env.hall(&env.repo, &["init"]).code, 0);
    assert_eq!(fs::read_to_string(shared.join("mine")).unwrap(), "private");
    symlink(&shared, env.repo.join(".agents")).unwrap();
    let ok = env.hall(&env.repo, &["setup", "antigravity"]);
    assert_eq!(ok.code, 0, "{}", ok.stdout);
    let old = r#"{"hooks":{"Stop":[{"command":"hall hook stop"}]},"mine":true}"#;
    fs::write(shared.join("hooks.json"), old).unwrap();
    assert_ne!(env.hall(&env.repo, &["setup", "antigravity"]).code, 0);
    assert_eq!(fs::read_to_string(shared.join("hooks.json")).unwrap(), old);
}

#[test]
fn every_engines_edits_and_pushes_go_through_the_gate() {
    let env = Env::initialized();
    for (engine, edit, push) in calls(&env.repo) {
        for (input, code) in [(edit, "NO_ITEM"), (push, "GATE_DENIED")] {
            let args = ["pre-tool-use", "--engine", engine];
            let v = hook(&env, &args, input.clone(), &[]).unwrap();
            let (d, reason) = if engine == "codex" {
                let o = &v["hookSpecificOutput"];
                (&o["permissionDecision"], &o["permissionDecisionReason"])
            } else {
                (&v["decision"], &v["reason"])
            };
            assert_eq!(d, "deny", "{engine}: {v}");
            assert!(reason.as_str().unwrap().contains(code), "{engine}: {v}");
            assert_eq!(hook(&env, &args, input, &[("HALL_NO_HOOKS", "1")]), None);
        }
    }
    // Nothing outside a Hallmark repository.
    for (engine, edit, push) in calls(&env.root) {
        for input in [edit, push] {
            assert_eq!(
                hook(&env, &["pre-tool-use", "--engine", engine], input, &[]),
                None
            );
        }
    }
}

#[test]
fn antigravity_sessions_start_bind_and_record() {
    let env = Env::initialized();
    let (id, wt) = env.new_item("Agy");
    let agy = |more: Value| {
        let mut v = json!({ "conversationId": "agy", "workspacePaths": [p(&wt)], "lastUserInput": "build it" });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        v
    };
    let first = hook(&env, &["PreInvocation"], agy(json!({})), &[]).unwrap();
    let text = first["injectSteps"][0]["ephemeralMessage"]
        .as_str()
        .unwrap();
    assert!(text.contains(&id), "{first}");
    // Each later call to the model says nothing again.
    assert_eq!(
        hook(
            &env,
            &["PreInvocation"],
            agy(json!({ "invocationNum": 1 })),
            &[]
        ),
        None
    );

    // PostToolUse doesn't name the command; the commit is recorded still.
    let run = json!({ "toolCall": { "name": "run_command",
        "args": { "CommandLine": "git commit -m x", "Cwd": p(&wt) } } });
    assert_eq!(hook(&env, &["PreToolUse"], agy(run.clone()), &[]), None);
    fs::write(wt.join("first.txt"), "first").unwrap();
    crate::common::git(&wt, &["add", "first.txt"]);
    crate::common::git(&wt, &["commit", "-q", "-m", "unkeyed agy"]);
    hook(&env, &["PostToolUse"], agy(json!({"stepIdx":1})), &[]);
    let mut commit = run;
    commit["stepIdx"] = json!(2);
    hook(&env, &["PreToolUse"], agy(commit), &[]);
    let ls = json!({"stepIdx":3,"toolCall":{"name":"run_command","args":{"CommandLine":"ls"}}});
    hook(&env, &["PreToolUse"], agy(ls), &[]);
    hook(&env, &["PostToolUse"], agy(json!({"stepIdx":3})), &[]);
    fs::write(wt.join("a.txt"), "a").unwrap();
    crate::common::git(&wt, &["add", "a.txt"]);
    crate::common::git(&wt, &["commit", "-q", "-m", "from agy"]);
    assert_eq!(
        hook(&env, &["PostToolUse"], agy(json!({ "stepIdx": 2 })), &[]),
        None
    );
    assert_eq!(hook(&env, &["Stop"], agy(json!({})), &[]), None);

    let log = env.hall(&env.repo, &["log", &id]).stdout;
    assert_eq!(log.matches("build it").count(), 1, "{log}");
    assert!(log.contains("unkeyed agy"), "{log}");
    assert!(log.contains("from agy"), "{log}");
}

#[test]
fn gemini_and_codex_bind_from_the_reply_and_record_the_turn() {
    let env = Env::initialized();
    for (engine, tool, before, after, stop, said) in [
        (
            "gemini",
            "run_shell_command",
            "BeforeAgent",
            "AfterTool",
            "AfterAgent",
            "prompt_response",
        ),
        (
            "codex",
            "Bash",
            "UserPromptSubmit",
            "PostToolUse",
            "Stop",
            "last_assistant_message",
        ),
    ] {
        let (id, _) = env.new_item(engine);
        let base = json!({ "session_id": engine, "cwd": p(&env.repo) });
        let with = |more: Value| {
            let mut v = base.clone();
            v.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            v
        };
        let run = |event: &str, v: Value| hook(&env, &[event, "--engine", engine], v, &[]);
        let start = run("SessionStart", with(json!({ "source": "startup" }))).unwrap();
        assert_eq!(start["hookSpecificOutput"]["hookEventName"], "SessionStart");
        run(before, with(json!({ "prompt": format!("ask {engine}") })));
        let reply = format!("{{\"id\":\"{id}\"}}");
        let reply = if engine == "gemini" {
            json!({ "llmContent": format!("Output: {reply}") })
        } else {
            json!(reply)
        };
        run(
            after,
            with(
                json!({ "tool_name": tool, "tool_input": { "command": "hall new x" }, "tool_response": reply }),
            ),
        );
        run(stop, with(json!({ said: format!("done by {engine}") })));
        let log = env.hall(&env.repo, &["log", &id]).stdout;
        assert!(log.contains(&format!("ask {engine}")), "{log}");
        assert!(log.contains(&format!("done by {engine}")), "{log}");
    }
}

#[test]
fn automatic_setup_preserves_personal_opencode_plugin() {
    let env = Env::initialized();
    let path = env
        .root
        .join("engines/.config/opencode/plugins/hallmark.js");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let personal = "export const hallmark = async () => ({});";
    fs::write(&path, personal).unwrap();
    env.hall(
        &env.repo,
        &["setup", "--defaults", "--no-daemon", "--no-notify"],
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), personal);
    assert_ne!(env.hall(&env.repo, &["setup", "opencode"]).code, 0);
}

#[test]
#[cfg(unix)]
fn adoption_quotes_link_targets() {
    for args in [
        vec!["init"],
        vec!["setup", "--defaults", "--no-daemon", "--no-notify"],
    ] {
        let env = Env::new();
        let name = "team rules;$(whoami).md";
        let glob = ":(glob)**";
        std::os::unix::fs::symlink(glob, env.repo.join("GEMINI.md")).unwrap();
        let link = env.repo.join("CLAUDE.md");
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(name, link).unwrap();
        let out = env.hall(&env.repo, &args);
        assert!(
            out.json["next"].as_array().unwrap().iter().any(|c| {
                let cmd = c.as_str().unwrap();
                cmd.starts_with("git --literal-pathspecs add -- ")
                    && cmd.contains(&format!("'{name}'"))
                    && cmd.contains(&format!("'{glob}'"))
            }),
            "{}",
            out.stdout
        );
    }
}

#[test]
fn foreign_questions_never_restart_in_main() {
    use crate::common::git;
    let check = |engine: &str, case: &str| {
        let env = Env::initialized();
        let (id, wt) = if case == "main" {
            git(&env.repo, &["switch", "-c", "feature/adopted"]);
            let out = env.hall(&env.repo, &["adopt"]);
            let id = out.json["id"].as_str().unwrap().to_owned();
            (id, env.repo.clone())
        } else {
            env.new_item(case)
        };
        let ask = env.hall(&wt, &["ask", "which?"]);
        let qid = ask.json["qid"].as_str().unwrap();
        hook(
            &env,
            &["post-tool-use", "--engine", engine],
            json!({"session_id":"foreign","cwd":p(&wt), "tool_name":"Bash",
                "tool_input":{"command":"hall ask which"}, "tool_response":ask.stdout}),
            &[],
        );
        match case {
            "missing" => fs::rename(&wt, wt.with_extension("gone")).unwrap(),
            "wrong branch" => {
                git(&wt, &["switch", "-c", "other"]);
            }
            "foreign" => {
                let branch = git(&wt, &["branch", "--show-current"]);
                fs::rename(&wt, wt.with_extension("gone")).unwrap();
                git(&env.repo, &["clone", "-b", &branch, ".", &p(&wt)]);
            }
            "main" => {}
            _ => unreachable!(),
        }
        let detail = env.hall(&env.repo, &["inbox", qid]);
        let why = detail.json["why"].as_str().unwrap();
        let does = detail.json["actions"][0]["does"].as_str().unwrap();
        assert!(why.contains("no run starts"), "{case}: {why}");
        assert!(does.contains("left in the inbox"), "{case}: {does}");
        assert_eq!(env.hall(&env.repo, &["answer", qid, "blue"]).code, 0);
        assert_eq!(resume_tick(&env), "worked");
        assert!(env.fake_calls().is_empty(), "{engine}");
        assert!(
            env.journal(&id)
                .iter()
                .any(|e| e["notification_type"] == "answer_handed_back")
        );
    };
    for engine in ["gemini", "opencode"] {
        for case in ["missing", "wrong branch", "foreign", "main"] {
            check(engine, case);
        }
    }
}

#[test]
fn foreign_questions_restart_with_the_request_and_answer() {
    for engine in ["gemini", "opencode"] {
        let env = Env::initialized();
        let (id, wt) = env.new_item("question");
        let ask = env.hall(&wt, &["ask", "which?"]);
        let qid = ask.json["qid"].as_str().unwrap();
        hook(
            &env,
            &["post-tool-use", "--engine", engine],
            json!({
                "session_id":"foreign","cwd":p(&wt), "tool_name":"Bash",
                "tool_input":{"command":"hall ask which"}, "tool_response":ask.stdout
            }),
            &[],
        );
        let answer = env.hall(&wt, &["answer", qid, "blue"]);
        assert_eq!(answer.code, 0);
        assert!(answer.json.get("resume").is_none());
        let script = env.script(json!([{"role":"resume"}]));
        let run = env.hall_fake(
            &env.repo,
            &script,
            &["daemon", "run", "--once", "--only", "resume"],
        );
        assert_eq!(
            run.json["steps"][0]["progress"], "worked",
            "{engine}: {}",
            run.stdout
        );
        let calls = env.fake_calls();
        assert_eq!(calls.len(), 1, "{engine}");
        let call = &calls[0];
        assert_eq!(call["engine"], engine);
        assert!(call.get("resume").is_none());
        assert_eq!(p(Path::new(call["cwd"].as_str().unwrap())), p(&wt));
        for expected in [
            &id,
            "question",
            "which?",
            "blue",
            &format!("hall log {id} --kind all"),
        ] {
            assert!(
                call["prompt"].as_str().unwrap().contains(expected),
                "{engine}: {call}"
            );
        }
        assert!(
            env.journal(&id)
                .iter()
                .any(|e| e["event"] == "answer_delivered" && e["session"] == "foreign"),
            "{engine}"
        );
        assert!(env.hall(&wt, &["log", &id]).stdout.contains("blue"));
    }
}

#[test]
fn foreign_failed_resume_does_not_suggest_claude() {
    let env = Env::initialized();
    let (_, wt) = env.new_item("gemini question");
    let ask = env.hall(&wt, &["ask", "which?"]);
    let qid = ask.json["qid"].as_str().unwrap();
    hook(
        &env,
        &["post-tool-use", "--engine", "gemini"],
        json!({
            "session_id": "gem-1", "cwd": p(&wt), "tool_name": "Bash",
            "tool_input": {"command": "hall ask which"}, "tool_response": ask.stdout
        }),
        &[],
    );
    assert_eq!(env.hall(&wt, &["answer", qid, "blue"]).code, 0);
    let script = env.script(json!([
        {"role": "resume", "fail": "error"},
        {"role": "resume", "fail": "error"}
    ]));
    let tick = || {
        env.hall_fake(
            &env.repo,
            &script,
            &["daemon", "run", "--once", "--only", "resume"],
        )
    };
    let first = tick();
    assert!(
        first.json["steps"][0]["what"]
            .as_str()
            .unwrap()
            .contains("retrying"),
        "{}",
        first.stdout
    );
    let second = tick();
    assert!(
        second.json["steps"][0]["what"]
            .as_str()
            .unwrap()
            .contains("filed"),
        "{}",
        second.stdout
    );
    let inbox = env.hall(&env.repo, &["inbox"]);
    assert!(
        inbox
            .stdout
            .contains("return to your Gemini CLI session gem-1"),
        "{}",
        inbox.stdout
    );
    assert!(
        !inbox.stdout.contains("claude --resume"),
        "{}",
        inbox.stdout
    );
    let waiting = inbox.json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "session_waiting")
        .expect("session_waiting entry");
    assert_eq!(
        waiting["answer_with"][0],
        "return to your Gemini CLI session gem-1"
    );
}

fn resume_tick(env: &Env) -> Value {
    let script = env.script(json!([{"role":"resume"}]));
    let run = env.hall_fake(
        &env.repo,
        &script,
        &["daemon", "run", "--once", "--only", "resume"],
    );
    run.json["steps"][0]["progress"].clone()
}

#[test]
fn answers_no_run_may_take_are_left_for_you() {
    let env = Env::initialized();
    let (_, wt) = env.new_item("question");
    // Codex can't commit for an item; nothing else knows a repo question.
    let asked = [
        ("codex", &wt, "which colour?"),
        ("codex", &wt, "which size?"),
        ("gemini", &env.repo, "Delete the old migrations?"),
        ("opencode", &env.repo, "Drop the table?"),
    ];
    let mut qids = Vec::new();
    for (engine, dir, text) in asked {
        let ask = env.hall(dir, &["ask", text]);
        qids.push(ask.json["qid"].as_str().unwrap().to_string());
        hook(
            &env,
            &["post-tool-use", "--engine", engine],
            json!({
                "session_id":engine, "cwd":p(dir), "tool_name":"Bash",
                "tool_input":{"command":"hall ask x"}, "tool_response":ask.stdout
            }),
            &[],
        );
    }
    for qid in &qids {
        assert_eq!(env.hall(&env.repo, &["answer", qid, "yes"]).code, 0);
    }
    for _ in &qids {
        assert_eq!(resume_tick(&env), "worked");
    }
    assert_eq!(resume_tick(&env), "idle");
    assert!(env.fake_calls().is_empty());
    let inbox = env.hall(&env.repo, &["inbox"]).stdout;
    // Each answer is shown, though two share a session.
    for qid in &qids {
        assert!(
            inbox.contains(&format!("{qid} is answered: yes")),
            "{inbox}"
        );
    }
    assert!(
        inbox.contains("return to your Codex session codex"),
        "{inbox}"
    );
    assert!(!inbox.contains("claude --resume"), "{inbox}");

    // Passing on one answer or reopening the session must not clear the
    // handed-back entries; they stay until dismissed.
    hook(
        &env,
        &["UserPromptSubmit", "--engine", "codex"],
        json!({ "session_id": "codex", "cwd": p(&wt), "prompt": "colour is yes" }),
        &[],
    );
    hook(
        &env,
        &["SessionStart", "--engine", "codex"],
        json!({ "session_id": "codex", "cwd": p(&wt), "source": "resume" }),
        &[],
    );
    let after = env.hall(&env.repo, &["inbox"]);
    for qid in &qids[..2] {
        assert!(
            after.stdout.contains(&format!("{qid} is answered: yes")),
            "handed-back {qid} disappeared after prompt/session start:\n{}",
            after.stdout
        );
        assert!(
            !after.stdout.contains(&format!("{qid} {qid}")),
            "duplicate qid in inbox:\n{}",
            after.stdout
        );
    }
    let codex_qids: Vec<&str> = after.json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["session"] == "codex")
        .filter_map(|e| e["qid"].as_str())
        .collect();
    assert_eq!(codex_qids.len(), 2, "{}", after.stdout);
    assert_ne!(codex_qids[0], codex_qids[1], "{}", after.stdout);
}

#[test]
fn inbox_explain_reflects_engine_answer_delivery() {
    let env = Env::initialized();
    let (_, wt) = env.new_item("delivery wording");
    let cases = [
        (
            "codex",
            &wt,
            "codex question?",
            "no run starts",
            "left in the inbox for your Codex session",
        ),
        (
            "gemini",
            &wt,
            "gemini item?",
            "a new Gemini CLI run starts",
            "a new Gemini CLI run starts",
        ),
        (
            "gemini",
            &env.repo,
            "gemini repo?",
            "no run starts",
            "left in the inbox for your Gemini CLI session",
        ),
    ];
    for (engine, dir, text, expected_why, expected_does) in cases {
        let ask = env.hall(dir, &["ask", text]);
        let qid = ask.json["qid"].as_str().unwrap().to_string();
        hook(
            &env,
            &["post-tool-use", "--engine", engine],
            json!({
                "session_id": format!("{engine}-s"), "cwd": p(dir), "tool_name": "Bash",
                "tool_input": {"command": "hall ask x"}, "tool_response": ask.stdout
            }),
            &[],
        );
        let detail = env.hall(&env.repo, &["inbox", &qid]);
        assert_eq!(detail.code, 0, "{engine}: {}", detail.stdout);
        let why = detail.json["why"].as_str().unwrap();
        let does = detail.json["actions"][0]["does"].as_str().unwrap();
        assert!(why.contains(expected_why), "{engine}: {why}");
        assert!(!why.contains("session resumes"), "{engine}: {why}");
        assert!(does.contains(expected_does), "{engine}: {does}");
        assert!(!does.contains("resumes with it"), "{engine}: {does}");
    }
}

#[test]
fn antigravity_questions_match_the_worktree_and_exact_text() {
    let env = Env::initialized();
    let (a, wa) = env.new_item("first");
    let (b, wb) = env.new_item("second");
    for (session, wt) in [("a", &wa), ("b", &wb)] {
        hook(
            &env,
            &["PreToolUse"],
            json!({
                "conversationId":session, "workspacePaths":[p(wt)], "stepIdx":1,
                "toolCall":{"name":"run_command","args":{"CommandLine":"hall ask 'which color?'","Cwd":p(wt)}}
            }),
            &[],
        );
        assert_eq!(env.hall(wt, &["ask", "which color?"]).code, 0);
        assert_eq!(env.hall(wt, &["ask", "color?"]).code, 0);
    }
    for (session, wt, id) in [("a", &wa, a), ("b", &wb, b)] {
        hook(
            &env,
            &["PostToolUse"],
            json!({
                "conversationId":session, "workspacePaths":[p(wt)], "stepIdx":1
            }),
            &[],
        );
        let events = env.journal(&id);
        let linked = events
            .iter()
            .find(|e| e["event"] == "question_session")
            .unwrap();
        assert_eq!(linked["session"], session);
        assert_eq!(
            linked["qid"],
            events.iter().find(|e| e["text"] == "which color?").unwrap()["qid"]
        );
    }
}

#[test]
fn antigravity_questions_resume_the_conversation() {
    let env = Env::initialized();
    let (_, wt) = env.new_item("question");
    let step = json!({ "conversationId": "agy", "workspacePaths": [p(&wt)], "stepIdx": 4,
        "toolCall": { "name": "run_command",
            "args": { "CommandLine": "hall ask 'Is it \"blue\"?'", "Cwd": p(&wt) } } });
    hook(&env, &["PreToolUse"], step, &[]);
    let ask = env.hall(&wt, &["ask", "Is it \"blue\"?"]);
    let qid = ask.json["qid"].as_str().unwrap();
    // PostToolUse carries neither the command nor what it printed.
    hook(
        &env,
        &["PostToolUse"],
        json!({ "conversationId": "agy", "workspacePaths": [p(&wt)], "stepIdx": 4 }),
        &[],
    );
    assert_eq!(env.hall(&wt, &["answer", qid, "yes"]).code, 0);
    assert_eq!(resume_tick(&env), "worked");
    let calls = env.fake_calls();
    assert_eq!(calls[0]["engine"], "antigravity");
    assert_eq!(calls[0]["resume"], "agy");
}

/// An answer for an engine that rests waits, and the next one goes out.
#[test]
fn an_answer_for_a_resting_engine_holds_up_no_other() {
    let env = Env::initialized();
    let (_, wt) = env.new_item("question");
    let asked = |engine: &str| {
        let ask = env.hall(&wt, &["ask", &format!("{engine}?")]);
        hook(
            &env,
            &["post-tool-use", "--engine", engine],
            json!({
                "session_id": engine, "cwd": p(&wt), "tool_name": "Bash",
                "tool_input": {"command": "hall ask x"}, "tool_response": ask.stdout
            }),
            &[],
        );
        let qid = ask.json["qid"].as_str().unwrap().to_string();
        assert_eq!(env.hall(&wt, &["answer", &qid, "yes"]).code, 0);
    };
    asked("gemini");
    asked("opencode");
    let file = env.repo.join(".git/hallmark/engine-limits.json");
    let state = json!({"limits": {}, "last": {}, "backoffs":
        {"gemini": {"failures": 1, "until": "2099-01-01T00:00:00Z"}}});
    std::fs::write(&file, state.to_string()).unwrap();
    assert_eq!(resume_tick(&env), "worked");
    assert_eq!(resume_tick(&env), "idle");
    assert_eq!(env.fake_calls().len(), 1);
    assert_eq!(env.fake_calls()[0]["engine"], "opencode");
    std::fs::remove_file(&file).unwrap();
    assert_eq!(resume_tick(&env), "worked");
    assert_eq!(env.fake_calls()[1]["engine"], "gemini");
}

#[test]
fn other_engines_notifications_offer_no_claude_command() {
    let env = Env::initialized();
    hook(
        &env,
        &["Notification", "--engine", "gemini"],
        json!({ "session_id": "gem", "cwd": p(&env.repo), "message": "May I?" }),
        &[],
    );
    let inbox = env.hall(&env.repo, &["inbox", "--notices"]).stdout;
    assert!(
        inbox.contains("return to your Gemini CLI session gem"),
        "{inbox}"
    );
    assert!(!inbox.contains("claude --resume"), "{inbox}");
}

#[test]
fn disabled_mcp_is_preserved_and_reported() {
    let env = Env::initialized();
    for (engine, file, text) in [
        (
            "codex",
            ".codex/config.toml",
            "[mcp_servers.hallmark]\nenabled = false\n",
        ),
        (
            "opencode",
            ".config/opencode/opencode.json",
            r#"{"mcp":{"hallmark":{"enabled":false}}}"#,
        ),
    ] {
        let path = env.root.join("engines").join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        assert_eq!(env.hall(&env.repo, &["setup", engine]).code, 0);
        assert!(fs::read_to_string(path).unwrap().contains("false"));
        let d = env.hall(&env.repo, &["doctor"]);
        let i = d.json["integrations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["engine"] == engine)
            .unwrap();
        assert_eq!(i["ok"], false);
        assert_eq!(i["parts"][2]["state"], "disabled");
        // Setup leaves the server disabled, so it isn't offered as the fix.
        assert!(i.get("fix").is_none_or(Value::is_null), "{i}");
        let setup = json!(format!("hall setup {engine}"));
        assert!(!d.json["next"].as_array().unwrap().contains(&setup));
        assert!(
            i["parts"][2]["detail"]
                .as_str()
                .unwrap()
                .contains("enabled")
        );
        assert_eq!(
            env.hall(&env.repo, &["engines", "check", engine]).json["checks"][0]["integration"],
            *i
        );
    }
}

#[cfg(unix)]
#[test]
fn usual_install_location_counts_without_config() {
    let env = Env::new();
    let bin = env.root.join(".local/bin/codex");
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    fs::write(&bin, "").unwrap();
    let run = |args: &[&str]| -> Value {
        let out = env
            .cmd(&env.repo)
            .env("HOME", &env.root)
            .env("PATH", "/usr/bin:/bin")
            .env_remove("HALL_CODEX")
            .args(args)
            .output()
            .unwrap();
        serde_json::from_slice(&out.stdout).unwrap()
    };
    assert!(
        run(&["doctor"])["integrations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["engine"] == "codex")
    );
    run(&["setup", "--defaults", "--no-daemon", "--no-notify"]);
    assert!(env.root.join("engines/.codex/hooks.json").exists());
}

#[cfg(unix)]
#[test]
fn renamed_hooks_are_quoted_and_replaced_in_place() {
    let env = Env::new();
    for name in ["hall-dev", "it's $build hall-dev"] {
        let bin = env.root.join(name);
        fs::copy(env!("CARGO_BIN_EXE_hall"), &bin).unwrap();
        for _ in 0..2 {
            env.cmd_exe(&bin, &env.repo)
                .args(["setup", "codex"])
                .assert()
                .success();
            let hooks = read(env.root.join("engines/.codex/hooks.json"));
            for groups in hooks["hooks"].as_object().unwrap().values() {
                assert_eq!(groups.as_array().unwrap().len(), 1);
                let cmd = groups[0]["hooks"][0]["command"].as_str().unwrap();
                assert_eq!(shlex::split(cmd).unwrap()[0], p(&bin));
                if name.contains('$') {
                    assert!(cmd.contains("'\\''"));
                }
            }
        }
    }
}

#[test]
fn generated_hooks_dispatch_every_event() {
    let env = Env::initialized();
    let home = env.root.join("engines");
    let exe = dunce::canonicalize(env!("CARGO_BIN_EXE_hall")).unwrap();
    for (engine, path, events) in [
        (
            "antigravity",
            home.join(".gemini/config/plugins/hallmark/hooks.json"),
            vec![
                ("PreInvocation", "pre-invocation", ""),
                (
                    "PreToolUse",
                    "pre-tool-use",
                    "run_command|write_to_file|replace_file_content|multi_replace_file_content|write_file|edit_file",
                ),
                ("PostToolUse", "post-tool-use", "run_command"),
                ("Stop", "stop", ""),
            ],
        ),
        (
            "gemini",
            home.join(".gemini/extensions/hallmark/hooks/hooks.json"),
            vec![
                ("SessionStart", "session-start", ""),
                ("BeforeAgent", "user-prompt-submit", ""),
                (
                    "BeforeTool",
                    "pre-tool-use",
                    "run_shell_command|write_file|replace",
                ),
                ("AfterTool", "post-tool-use", "run_shell_command"),
                ("AfterAgent", "stop", ""),
                ("Notification", "notification", ""),
            ],
        ),
        (
            "codex",
            home.join(".codex/hooks.json"),
            vec![
                ("SessionStart", "session-start", ""),
                ("UserPromptSubmit", "user-prompt-submit", ""),
                (
                    "PreToolUse",
                    "pre-tool-use",
                    "Bash|shell|shell_command|local_shell|exec_command|apply_patch|Edit|Write",
                ),
                (
                    "PostToolUse",
                    "post-tool-use",
                    "Bash|shell|shell_command|local_shell|exec_command",
                ),
                ("Stop", "stop", ""),
            ],
        ),
        (
            "claude",
            env.home
                .join("claude-plugin/plugins/hallmark/hooks/hooks.json"),
            vec![
                ("SessionStart", "session-start", ""),
                ("UserPromptSubmit", "user-prompt-submit", ""),
                (
                    "PreToolUse",
                    "pre-tool-use",
                    "Edit|Write|MultiEdit|NotebookEdit|Bash",
                ),
                ("PostToolUse", "post-tool-use", "Bash|Edit|Write|MultiEdit"),
                ("Stop", "stop", ""),
                ("Notification", "notification", ""),
            ],
        ),
    ] {
        env.hall(&env.repo, &["setup", engine]);
        let config = read(path);
        let agy = engine == "antigravity";
        let hooks = &config[if agy { "hallmark" } else { "hooks" }];
        assert_eq!(hooks.as_object().unwrap().len(), events.len());
        for (event, sub, matcher) in events {
            let mut command = hallmark::commands::new::shell_quote(&exe.to_string_lossy());
            command.push_str(&format!(" hook {sub}"));
            if engine != "claude" {
                command.push_str(&format!(" --engine {engine}"));
            }
            let handler = json!({"type":"command","command":command,"timeout":if engine=="gemini"{10000}else{10}});
            let expected = if !matcher.is_empty() {
                json!([{"matcher":matcher,"hooks":[handler]}])
            } else if agy {
                json!([handler])
            } else {
                json!([{"hooks":[handler]}])
            };
            assert_eq!(hooks[event], expected, "{engine} {event}");
        }
    }
}

/// Every file under `dir`, with its text.
fn tree(dir: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().is_dir() {
            out.extend(tree(&e.path()));
        } else {
            out.push((p(&e.path()), fs::read_to_string(e.path()).unwrap()));
        }
    }
    out.sort();
    out
}

fn read(path: PathBuf) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn setup_puts_everything_in_each_engine_and_repeats_safely() {
    let env = Env::initialized();
    let home = env.root.join("engines");
    // What people already have.
    let (codex, oc) = (home.join(".codex"), home.join(".config/opencode"));
    fs::create_dir_all(&codex).unwrap();
    fs::create_dir_all(&oc).unwrap();
    fs::write(codex.join("config.toml"), "# mine\nmodel = \"m\"\n").unwrap();
    fs::write(codex.join("AGENTS.md"), "# My rules\n").unwrap();
    fs::write(
        codex.join("hooks.json"),
        r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"/old/hall hook stop"}]},{"hooks":[{"type":"command","command":"mine"}]}]}}"#,
    )
    .unwrap();
    fs::write(
        oc.join("opencode.json"),
        "{\n  \"theme\": \"x\",\n  \"mcp\": {\"mine\": {\"type\": \"remote\"}},\n  \"instructions\": [\"mine.md\"]\n}\n",
    )
    .unwrap();

    let before = tree(&home);
    for engine in ["antigravity", "codex", "gemini", "opencode"] {
        let r = env.hall(&env.repo, &["setup", engine, "--dry-run"]);
        assert_eq!(r.code, 0, "{}", r.stdout);
        assert!(r.stdout.contains("planned"), "{}", r.stdout);
    }
    assert_eq!(tree(&home), before, "a dry run writes nothing");

    // Several at once leave what one leaves.
    for engine in ["antigravity", "codex", "gemini", "opencode"] {
        let runs: Vec<_> = (0..4)
            .map(|_| {
                env.std_cmd(&env.repo)
                    .args(["setup", engine])
                    .stdout(Stdio::null())
                    .spawn()
                    .unwrap()
            })
            .collect();
        for mut c in runs {
            assert!(c.wait().unwrap().success(), "{engine}");
        }
    }
    let once = tree(&home);
    for engine in ["antigravity", "codex", "gemini", "opencode"] {
        assert_eq!(env.hall(&env.repo, &["setup", engine]).code, 0);
    }
    assert_eq!(tree(&home), once, "a second run changes nothing");
    assert!(!once.iter().any(|(f, _)| f.contains(".hall-")));

    let agy = home.join(".gemini/config/plugins/hallmark");
    let gem = home.join(".gemini/extensions/hallmark");
    for f in [
        agy.join("plugin.json"),
        agy.join("rules/AGENTS.md"),
        gem.join("GEMINI.md"),
        gem.join("hooks/hooks.json"),
        oc.join("plugins/hallmark.js"),
        oc.join("hallmark/AGENTS.md"),
    ] {
        assert!(f.is_file(), "{}", f.display());
    }
    for d in [&agy, &gem, &codex, &oc] {
        assert!(d.join("skills/hallmark/SKILL.md").is_file());
    }
    let hooks = &read(agy.join("hooks.json"))["hallmark"];
    assert_eq!(hooks["PreInvocation"][0]["type"], "command", "{hooks}");
    let pre = &hooks["PreToolUse"][0];
    assert!(pre["matcher"].as_str().unwrap().contains("run_command"));
    assert!(
        pre["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .ends_with("hook pre-tool-use --engine antigravity")
    );
    for f in [
        agy.join("mcp_config.json"),
        gem.join("gemini-extension.json"),
    ] {
        assert_eq!(read(f)["mcpServers"]["hallmark"]["args"], json!(["mcp"]));
    }

    let toml = fs::read_to_string(codex.join("config.toml")).unwrap();
    assert!(toml.starts_with("# mine\nmodel = \"m\"\n"), "{toml}");
    assert_eq!(toml.matches("[mcp_servers.hallmark]").count(), 1, "{toml}");
    let rules = fs::read_to_string(codex.join("AGENTS.md")).unwrap();
    assert!(rules.starts_with("# My rules\n"));
    assert_eq!(rules.matches("hallmark:start").count(), 1);
    let stop = &read(codex.join("hooks.json"))["hooks"]["Stop"];
    assert_eq!(stop.as_array().unwrap().len(), 2, "{stop}");
    assert_eq!(stop[1]["hooks"][0]["command"], "mine");
    let conf = read(oc.join("opencode.json"));
    assert_eq!(conf["mcp"]["mine"]["type"], "remote");
    assert_eq!(conf["mcp"]["hallmark"]["type"], "local");
    assert_eq!(conf["instructions"].as_array().unwrap().len(), 2, "{conf}");

    // A file hall can't merge into stops the setup before anything changes.
    fs::write(oc.join("opencode.json"), "{ // comment\n}").unwrap();
    fs::remove_file(oc.join("plugins/hallmark.js")).unwrap();
    let bad = env.hall(&env.repo, &["setup", "opencode"]);
    assert_ne!(bad.code, 0);
    assert!(bad.stdout.contains("not valid JSON"), "{}", bad.stdout);
    assert!(!oc.join("plugins/hallmark.js").exists());
}

#[test]
fn setup_preserves_user_rules_and_checks_each_hook_binary() {
    let env = Env::initialized();
    let home = env.root.join("engines");
    for (engine, rel) in [
        ("gemini", ".gemini/extensions/hallmark/GEMINI.md"),
        ("opencode", ".config/opencode/hallmark/AGENTS.md"),
        (
            "antigravity",
            ".gemini/config/plugins/hallmark/rules/AGENTS.md",
        ),
    ] {
        let file = home.join(rel);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "# My instructions\n").unwrap();
        for _ in 0..2 {
            assert_eq!(env.hall(&env.repo, &["setup", engine]).code, 0);
            let rules = fs::read_to_string(&file).unwrap();
            assert!(rules.contains("# My instructions"), "{rules}");
            assert_eq!(rules.matches("# Hallmark").count(), 1);
        }
    }
    assert_eq!(env.hall(&env.repo, &["setup", "codex"]).code, 0);
    let path = home.join(".codex/hooks.json");
    let mut hooks = read(path.clone());
    let pre = &mut hooks["hooks"]["PreToolUse"][0];
    assert!(pre["matcher"].as_str().unwrap().contains("exec_command"));
    pre["hooks"][0]["command"] = json!("/old/hall hook pre-tool-use --engine codex");
    fs::write(path, hooks.to_string()).unwrap();
    let r = env.hall(&env.repo, &["engines", "check", "codex"]);
    let part = &r.json["checks"][0]["integration"]["parts"][0];
    assert_eq!(part["detail"], "calls a different hall binary", "{part}");
}

#[test]
fn doctor_reports_stale_mcp_and_repairs_in_text_and_json() {
    use hallmark::commands::doctor::{Check, DoctorOut};
    use hallmark::output::Render;

    let env = Env::initialized();
    let home = env.root.join("engines");
    let configs = [
        (
            "claude",
            env.home.join("claude-plugin/plugins/hallmark/.mcp.json"),
        ),
        (
            "antigravity",
            home.join(".gemini/config/plugins/hallmark/mcp_config.json"),
        ),
        ("codex", home.join(".codex/config.toml")),
        (
            "gemini",
            home.join(".gemini/extensions/hallmark/gemini-extension.json"),
        ),
        ("opencode", home.join(".config/opencode/opencode.json")),
    ];
    for (engine, path) in &configs {
        // The missing Claude CLI leaves the local marketplace on disk.
        let r = env.hall(&env.repo, &["setup", engine]);
        assert_eq!(r.code == 0, *engine != "claude", "{}", r.stdout);
        let text = fs::read_to_string(path).unwrap();
        let exe = dunce::canonicalize(env!("CARGO_BIN_EXE_hall")).unwrap();
        let bin = exe.to_string_lossy();
        let stale = text
            .replace(&bin.replace('\\', "\\\\"), "/other/hall")
            .replace(&*bin, "/other/hall");
        assert_ne!(stale, text);
        fs::write(path, stale).unwrap();
    }
    let r = env.hall(&env.repo, &["doctor", "--json"]);
    // Render the real checks as they appear on a terminal.
    let checks = r.json["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| Check {
            name: c["name"].as_str().unwrap().into(),
            ok: c["ok"].as_bool().unwrap(),
            detail: c["detail"].as_str().unwrap().into(),
            fix: c["fix"].as_str().map(String::from),
        })
        .collect();
    let text = DoctorOut {
        healthy: false,
        checks,
        integrations: vec![],
        factory: None,
    }
    .render();
    for (engine, _) in configs {
        let fix = format!("hall setup {engine}");
        let i = r.json["integrations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["engine"] == engine)
            .unwrap();
        assert_eq!(i["fix"], fix);
        assert_eq!(
            i["parts"][2]["detail"], "calls a different hall binary",
            "{i}"
        );
        assert!(
            text.lines()
                .any(|l| l.contains("different hall binary") && l.ends_with(&fix)),
            "{text}"
        );
    }
}

#[test]
fn doctor_integration_contracts() {
    use hallmark::commands::doctor::{Check, DoctorOut};
    use hallmark::output::Render;
    let env = Env::initialized();
    for (engine, dir, hooks) in [
        ("codex", ".codex", "hooks.json"),
        ("gemini", ".gemini/extensions/hallmark", "hooks/hooks.json"),
        (
            "antigravity",
            ".gemini/config/plugins/hallmark",
            "hooks.json",
        ),
        ("opencode", ".config/opencode", "plugins/hallmark.js"),
    ] {
        let root = env.root.join("engines").join(dir);
        fs::create_dir_all(&root).unwrap();
        for state in ["missing", "ok", "outdated"] {
            let ok = state == "ok";
            if ok {
                assert_eq!(env.hall(&env.repo, &["setup", engine]).code, 0);
            } else if state == "outdated" {
                let path = root.join(hooks);
                let text = fs::read_to_string(&path).unwrap();
                let bin = dunce::canonicalize(env!("CARGO_BIN_EXE_hall")).unwrap();
                fs::write(
                    path,
                    text.replace(&bin.to_string_lossy().replace('\\', "\\\\"), "/old/hall"),
                )
                .unwrap();
            }
            let report = env.hall(&env.repo, &["doctor"]).json;
            let find = |key: &str, field: &str, value: &str| {
                report[key]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|row| row[field] == value)
                    .unwrap()
                    .clone()
            };
            let check_name = format!("{engine} integration");
            let other = if state == "missing" {
                "not installed"
            } else {
                "up to date"
            };
            let hook = if state == "outdated" {
                "calls a different hall binary"
            } else {
                other
            };
            let detail = format!("hooks {hook}, plugin {other}, mcp {other}");
            let mut integration = json!({"engine":engine,"ok":ok,"parts":[
                {"name":"hooks","state":state,"detail":hook},
                {"name":"plugin","state":if state=="missing"{"missing"}else{"ok"},"detail":other},
                {"name":"mcp","state":if state=="missing"{"missing"}else{"ok"},"detail":other}
            ]});
            let mut row = json!({"name":check_name,"ok":ok,"detail":detail});
            if !ok {
                let fix = format!("hall setup {engine}");
                integration["fix"] = json!(fix);
                row["fix"] = json!(fix);
                assert!(report["next"].as_array().unwrap().contains(&json!(fix)));
            }
            assert_eq!(find("integrations", "engine", engine), integration);
            let check = find("checks", "name", &check_name);
            assert_eq!(check, row);
            let rendered = DoctorOut {
                healthy: ok,
                checks: vec![Check {
                    name: check_name.clone(),
                    ok,
                    detail: check["detail"].as_str().unwrap().into(),
                    fix: check["fix"].as_str().map(String::from),
                }],
                integrations: vec![],
                factory: None,
            }
            .render();
            let expected = if ok {
                format!("✓ {check_name}: {detail}\n")
            } else {
                format!("✗ {check_name}: {detail}  →  hall setup {engine}\n")
            };
            assert_eq!(rendered, expected);
        }
    }
}

#[test]
fn setup_and_doctor_cover_the_engines_that_are_here() {
    let env = Env::new();
    let codex = env.root.join("engines/.codex");
    fs::create_dir_all(&codex).unwrap();
    let find = |r: &crate::common::Reply| {
        let all = r.json["integrations"].as_array().unwrap().clone();
        all.into_iter().find(|i| i["engine"] == "codex").unwrap()
    };
    let i = find(&env.hall(&env.repo, &["doctor", "--json"]));
    assert_eq!(i["parts"][0]["state"], "missing", "{i}");
    assert_eq!(i["fix"], "hall setup codex");

    let mut cmd = env.cmd(&env.repo);
    for v in ["HALL_ANTIGRAVITY", "HALL_GEMINI", "HALL_OPENCODE"] {
        cmd.env(v, env.root.join("not-here"));
    }
    let out = cmd
        .args(["setup", "--defaults", "--no-daemon", "--no-notify"])
        .output()
        .unwrap();
    let r: Value = serde_json::from_slice(&out.stdout).unwrap();
    let status = |c: &str| {
        let steps = r["steps"].as_array().unwrap();
        steps.iter().find(|s| s["command"] == c).unwrap()["status"].clone()
    };
    assert_eq!(status("hall setup codex"), "done", "{r}");
    assert_eq!(status("hall setup gemini"), "skipped", "{r}");
    assert_eq!(status("hall init"), "done", "{r}");
    for f in ["CLAUDE.md", "AGENTS.md", "GEMINI.md"] {
        let t = fs::read_to_string(env.repo.join(f)).unwrap();
        assert_eq!(t.matches("hallmark:start").count(), 1, "{f}");
    }
    assert_eq!(find(&env.hall(&env.repo, &["doctor"]))["ok"], true);

    // Hooks that call another hall.
    let file = codex.join("hooks.json");
    let mut v = read(file.clone());
    for groups in v["hooks"].as_object_mut().unwrap().values_mut() {
        groups[0]["hooks"][0]["command"] = json!("/other/hall hook stop --engine codex");
    }
    fs::write(&file, v.to_string()).unwrap();
    let i = find(&env.hall(&env.repo, &["doctor"]));
    assert_eq!(
        i["parts"][0]["detail"], "calls a different hall binary",
        "{i}"
    );
    let text = env.hall(&env.repo, &["engines", "check", "codex"]);
    assert_eq!(text.json["checks"][0]["integration"], i);
}

/// The plugin itself, under node, against the real hall.
#[test]
fn the_opencode_plugin_blocks_and_tells() {
    let env = Env::initialized();
    assert_eq!(env.hall(&env.repo, &["setup", "opencode"]).code, 0);
    let js = fs::read_to_string(
        env.root
            .join("engines/.config/opencode/plugins/hallmark.js"),
    );
    fs::write(env.root.join("plugin.mjs"), js.unwrap()).unwrap();
    // A commit in an item's worktree, for the shell post-hook to record.
    let (id, wt) = env.new_item("adapter");
    fs::write(wt.join("work.txt"), "work").unwrap();
    for args in [
        &["add", "work.txt"][..],
        &["commit", "-qm", "opencode work"],
    ] {
        let git = std::process::Command::new("git")
            .args(args)
            .current_dir(&wt)
            .status();
        assert!(git.unwrap().success(), "{args:?}");
    }
    let test = env.root.join("test.mjs");
    let dir = json!(p(&env.repo));
    let wt = json!(p(&wt));
    let reply = json!(json!({ "id": id }).to_string());
    fs::write(
        &test,
        format!(
            r#"import assert from "node:assert/strict";
import {{ Hallmark }} from "./plugin.mjs";
const h = await Hallmark({{ directory: {dir} }});
await h["chat.message"]({{ sessionID: "s" }}, {{ parts: [{{ type: "text", text: "ask opencode" }}] }});
const system = [];
await h["experimental.chat.system.transform"]({{ sessionID: "s" }}, {{ system }});
assert.match(system.join(), /Hallmark tracks changes/);
await assert.rejects(h["tool.execute.before"]({{ tool: "write", sessionID: "s" }}, {{ args: {{ filePath: {dir} + "/src/a.rs" }} }}), /NO_ITEM/);
await h["tool.execute.before"]({{ tool: "bash", sessionID: "s" }}, {{ args: {{ command: "ls" }} }});
const after = (args, output) => h["tool.execute.after"]({{ tool: "bash", sessionID: "s", args }}, {{ output }});
await after({{ command: "hall new x" }}, {reply});
await after({{ command: "git commit -m work", workdir: {wt} }}, "");
await h["experimental.text.complete"]({{ sessionID: "s" }}, {{ text: "done by opencode" }});
await h.event({{ event: {{ type: "session.idle", properties: {{ sessionID: "s" }} }} }});
"#
        ),
    )
    .unwrap();
    let mut cmd = std::process::Command::new("node");
    cmd.arg(&test).env("HALL_HOME", &env.home);
    for v in ["HALL_NO_HOOKS", "HALL_HEADLESS", "HALL_ACTOR"] {
        cmd.env_remove(v);
    }
    match cmd.output() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            assert!(std::env::var_os("CI").is_none(), "node is needed here");
        }
        out => {
            let out = out.unwrap();
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{err}");
            // The prompt, the commit and the turn: all on the bound item.
            let log = env.hall(&env.repo, &["log", &id]).stdout;
            for said in ["ask opencode", "opencode work", "done by opencode"] {
                assert!(log.contains(said), "missing {said}: {log}");
            }
        }
    }
}

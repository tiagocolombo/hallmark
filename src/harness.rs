//! What each coding tool sends to `hall hook` and wants back (ADR 0108).
//! Hallmark's hooks think in Claude Code's terms; this translates the other
//! four into them, and the answer back.

use clap::ValueEnum;
use serde_json::{Value, json};

use crate::hooks::{HookEvent, HookInput};

/// The coding tool a hook runs in.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    ValueEnum,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Harness {
    Claude,
    /// Antigravity: camelCase protojson, `toolCall {name, args}`.
    Antigravity,
    /// Codex: Claude Code's shape; edits arrive as `apply_patch`.
    Codex,
    /// Gemini CLI: `BeforeTool`, `AfterTool`, `BeforeAgent`, `AfterAgent`.
    Gemini,
    /// OpenCode: sent by Hallmark's own plugin.
    #[value(name = "opencode")]
    OpenCode,
}

impl Harness {
    /// The tool's name, as you know it.
    pub fn label(self) -> &'static str {
        match self {
            Harness::Claude => "Claude Code",
            Harness::Antigravity => "Antigravity",
            Harness::Codex => "Codex",
            Harness::Gemini => "Gemini CLI",
            Harness::OpenCode => "OpenCode",
        }
    }
}

const SHELLS: &[&str] = &[
    "Bash",
    "bash",
    "shell",
    "shell_command",
    "local_shell",
    "exec_command",
    "run_command",
    "run_shell_command",
];
const EDITORS: &[&str] = &[
    "Edit",
    "Write",
    "MultiEdit",
    "NotebookEdit",
    "edit",
    "write",
    "multiedit",
    "patch",
    "apply_patch",
    "edit_file",
    "write_file",
    "replace",
    "write_to_file",
    "replace_file_content",
    "multi_replace_file_content",
];
/// Where a shell tool says which directory it runs in.
const DIRS: &[&str] = &["Cwd", "cwd", "workdir", "dir_path", "directory"];
const FILES: &[&str] = &[
    "file_path",
    "filePath",
    "TargetFile",
    "Path",
    "path",
    "notebook_path",
];

/// Reads a hook's stdin. `engine` is what the hook's command names; without
/// it, the shape tells.
pub fn parse(raw: &str, engine: Option<Harness>) -> (HookInput, Harness) {
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return (HookInput::default(), engine.unwrap_or(Harness::Claude));
    };
    let harness = engine.unwrap_or_else(|| detect(&v));
    if harness == Harness::Claude {
        return (serde_json::from_value(v).unwrap_or_default(), harness);
    }
    let text = |keys: &[&str]| first(&v, keys).map(String::from);
    let mut input = HookInput {
        step: v
            .get("stepIdx")
            .filter(|n| n.is_number() || n.is_string())
            .map(|n| n.as_str().map_or_else(|| n.to_string(), String::from)),
        session_id: text(&["session_id", "conversationId", "sessionID"]),
        transcript_path: text(&["transcript_path", "transcriptPath"]),
        cwd: text(&["cwd"]),
        prompt: text(&["prompt", "lastUserInput"]),
        last_assistant_message: text(&["last_assistant_message", "prompt_response"]),
        message: text(&["message"]),
        notification_type: text(&["notification_type"]),
        source: text(&["source"]),
        permission_mode: text(&["permission_mode"]),
        ..Default::default()
    };
    let call = v.get("toolCall").unwrap_or(&Value::Null);
    let name = first(&v, &["tool_name"]).or_else(|| first(call, &["name"]));
    let args = v
        .get("tool_input")
        .or_else(|| call.get("args"))
        .cloned()
        .unwrap_or(Value::Null);
    match name {
        Some(n) if SHELLS.contains(&n) => {
            input.tool_name = Some("Bash".into());
            input.tool_input = Some(json!({ "command": command(&args) }));
            // The command's own directory decides which repository it is in.
            if let Some(d) = first(&args, DIRS).filter(|d| !d.is_empty()) {
                let base = input.cwd.clone().or_else(|| workspace(&v, None));
                let dir = std::path::Path::new(base.as_deref().unwrap_or(".")).join(d);
                input.cwd = Some(dir.to_string_lossy().into_owned());
            }
        }
        Some(n) if EDITORS.contains(&n) => {
            input.tool_name = Some("Edit".into());
            input.files = match first(&args, FILES) {
                Some(p) => vec![p.to_string()],
                None => patched(first(&args, &["command", "patchText", "input", "patch"])),
            };
        }
        Some(n) => {
            input.tool_name = Some(n.to_string());
            input.tool_input = Some(args);
        }
        None => {}
    }
    if harness == Harness::Antigravity
        && let Some(file) = input
            .files
            .first()
            .filter(|f| std::path::Path::new(f).is_absolute())
        && let Some(root) = workspace(&v, Some(file))
    {
        input.cwd = Some(root);
    }
    if input.cwd.is_none() {
        input.cwd = workspace(&v, None);
    }
    if let Some(r) = v.get("tool_response") {
        input.tool_response = Some(json!({ "stdout": output(r) }));
    }
    (input, harness)
}

fn detect(v: &Value) -> Harness {
    let camel = ["hookEventName", "conversationId", "toolCall"];
    if camel.iter().any(|k| v.get(k).is_some()) {
        return Harness::Antigravity;
    }
    match first(v, &["hook_event_name"]) {
        Some("BeforeTool" | "AfterTool" | "BeforeAgent" | "AfterAgent") => Harness::Gemini,
        _ if first(v, &["tool_name"]) == Some("apply_patch") => Harness::Codex,
        _ => Harness::Claude,
    }
}

fn first<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| v.get(k).and_then(Value::as_str))
}

/// Antigravity can have several folders open: the one holding `file`, else
/// the first.
fn workspace(v: &Value, file: Option<&str>) -> Option<String> {
    let all: Vec<&str> = v
        .get("workspacePaths")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    file.and_then(|f| {
        all.iter()
            .filter(|w| std::path::Path::new(f).starts_with(w))
            .max_by_key(|w| w.len())
            .copied()
    })
    .or_else(|| {
        if file.is_none() {
            all.first().copied()
        } else {
            None
        }
    })
    .map(String::from)
}

/// A shell tool's command line; some send an argv, `["bash", "-lc", "…"]`.
fn command(args: &Value) -> String {
    let c = ["CommandLine", "command", "cmd"]
        .iter()
        .find_map(|k| args.get(k));
    match c {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(a)) => {
            let w: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
            match w.as_slice() {
                [_, flag, script] if matches!(*flag, "-c" | "-lc" | "/C" | "/c") => {
                    script.to_string()
                }
                _ => w
                    .iter()
                    .map(|x| crate::commands::new::shell_quote(x))
                    .collect::<Vec<_>>()
                    .join(" "),
            }
        }
        _ => String::new(),
    }
}

/// The files an `apply_patch` patch touches.
fn patched(patch: Option<&str>) -> Vec<String> {
    let marks = [
        "*** Add File: ",
        "*** Update File: ",
        "*** Delete File: ",
        "*** Move to: ",
    ];
    patch
        .unwrap_or_default()
        .lines()
        .filter_map(|l| marks.iter().find_map(|m| l.trim().strip_prefix(m)))
        .map(|p| p.trim().to_string())
        .collect()
}

/// What a shell tool printed, out of the shapes the tools wrap it in.
fn output(r: &Value) -> String {
    match r {
        Value::String(s) => match serde_json::from_str::<Value>(s) {
            Ok(v) if v.get("output").is_some() => output(&v["output"]),
            // Gemini CLI labels the first line: `Output: {"id": …}`.
            _ => s
                .lines()
                .map(|l| l.strip_prefix("Output: ").unwrap_or(l))
                .collect::<Vec<_>>()
                .join("\n"),
        },
        Value::Array(a) => a.iter().map(output).collect::<Vec<_>>().join("\n"),
        Value::Object(o) => ["stdout", "output", "llmContent", "text", "returnDisplay"]
            .iter()
            .find_map(|k| o.get(*k))
            .map(output)
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// Hallmark's answer, in the shape `harness` reads. None prints nothing.
pub fn emit(harness: Harness, event: HookEvent, v: Value) -> Option<Value> {
    if harness == Harness::Claude {
        return Some(v);
    }
    let out = v.get("hookSpecificOutput")?;
    if let Some(d) = first(out, &["permissionDecision"]) {
        // Only Claude Code takes an "allow" for an edit outside its folder;
        // elsewhere it would skip the tool's own question.
        if d == "allow" {
            return None;
        }
        let reason = first(out, &["permissionDecisionReason"]).unwrap_or_default();
        // Codex and OpenCode hooks can't ask: they would let the call through.
        return Some(match harness {
            Harness::Codex => json!({ "hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": reason,
            }}),
            Harness::OpenCode => json!({ "decision": "deny", "reason": reason }),
            _ => json!({ "decision": d, "reason": reason }),
        });
    }
    let text = first(out, &["additionalContext"])?;
    Some(match harness {
        Harness::Antigravity => json!({ "injectSteps": [{ "ephemeralMessage": text }] }),
        Harness::OpenCode => json!({ "context": text }),
        Harness::Gemini => json!({ "hookSpecificOutput": {
            "hookEventName": match event {
                HookEvent::UserPromptSubmit => "BeforeAgent",
                e => e.claude_name(),
            },
            "additionalContext": text,
        }}),
        _ => v.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_tools_shell_and_edits() {
        let root = tempfile::tempdir().unwrap();
        let w = root.path().join("w");
        let x = root.path().join("x");
        let target = x.join("a.rs");
        assert!(target.is_absolute());
        let agy = json!({ "conversationId": "c", "workspacePaths": [w, x], "stepIdx": 3,
            "toolCall": { "name": "replace_file_content", "args": { "TargetFile": target } } });
        let (i, h) = parse(&agy.to_string(), None);
        assert_eq!(h, Harness::Antigravity);
        assert_eq!(i.cwd.as_deref(), x.to_str());
        assert_eq!(i.files, [target.to_str().unwrap()]);

        let patch = json!({ "session_id": "s", "cwd": "/w", "tool_name": "apply_patch",
            "tool_input": { "command":
                "*** Begin Patch\n*** Update File: a.rs\n*** Move to: b.rs\n*** End Patch" } });
        let (i, h) = parse(&patch.to_string(), None);
        assert_eq!(h, Harness::Codex);
        assert_eq!(i.files, ["a.rs", "b.rs"]);

        let argv = json!({ "tool_name": "shell",
            "tool_input": { "command": ["bash", "-lc", "git push"] },
            "tool_response": "{\"output\":\"done\",\"metadata\":{}}" });
        let (i, _) = parse(&argv.to_string(), Some(Harness::Codex));
        assert_eq!(i.tool_input.unwrap()["command"], "git push");
        assert_eq!(i.tool_response.unwrap()["stdout"], "done");

        let gem = json!({ "session_id": "s", "cwd": "/w", "hook_event_name": "AfterTool",
            "tool_name": "run_shell_command",
            "tool_input": { "command": "hall new x", "dir_path": "sub" },
            "tool_response": { "llmContent": "Command: hall new x\nOutput: {\"id\":\"H-0001\"}" } });
        let (i, h) = parse(&gem.to_string(), None);
        assert_eq!(h, Harness::Gemini);
        assert!(i.cwd.unwrap().ends_with("sub"));
        let out = i.tool_response.unwrap();
        assert!(
            out["stdout"]
                .as_str()
                .unwrap()
                .ends_with("\n{\"id\":\"H-0001\"}")
        );
    }

    #[test]
    fn a_question_never_becomes_a_yes() {
        let ask = json!({ "hookSpecificOutput": { "hookEventName": "PreToolUse",
            "permissionDecision": "ask", "permissionDecisionReason": "why" } });
        let e = |h| emit(h, HookEvent::PreToolUse, ask.clone()).unwrap();
        assert_eq!(
            e(Harness::Codex)["hookSpecificOutput"]["permissionDecision"],
            "deny"
        );
        assert_eq!(e(Harness::OpenCode)["decision"], "deny");
        assert_eq!(e(Harness::Antigravity)["decision"], "ask");
        assert_eq!(e(Harness::Gemini)["decision"], "ask");
        let allow = json!({ "hookSpecificOutput": { "permissionDecision": "allow" } });
        assert!(emit(Harness::Codex, HookEvent::PreToolUse, allow).is_none());
    }
}

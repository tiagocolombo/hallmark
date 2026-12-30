//! OpenAI Codex CLI (`codex exec`) engine adapter (ADR 0078).
//!
//! Runs `codex exec --json` in read-only or workspace-write sandbox mode,
//! writes any JSON Schema to a temporary file passed via `--output-schema`,
//! parses Codex JSONL events into Hallmark trace lines, and validates the
//! structured result against the schema.

use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::time::Instant;
use tempfile::NamedTempFile;

use serde_json::{Value, json};

use crate::config::Tool;
use crate::engine::antigravity::{failed_with_stream, spawn_group, wait_output, write_stream_file};
use crate::engine::{
    build_print_result, compose_prompt, schema, trace_init, trace_result, trace_text, trace_tool,
    trace_tool_result,
};
use crate::runner::{Failure, RunOutcome, RunRequest, rate_limit};

const ARG_PROMPT_MAX: usize = 16_000;

/// Codex requires closed objects with every property required. Represent
/// omitted fields as null on the wire, keeping Hall's shared schemas intact.
fn strict_schema(schema: &mut Value) {
    if let Some(obj) = schema.as_object_mut() {
        obj.remove("examples");
    }
    if schema.get("type").is_none()
        && let Some(values) = schema["enum"].as_array()
        && values.iter().all(Value::is_string)
    {
        schema["type"] = json!("string");
    }
    if let Some(items) = schema.get_mut("items") {
        strict_schema(items);
    }
    if schema["type"] == "object" {
        let required = schema["required"].clone();
        let mut keys = Vec::new();
        if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
            for (name, field) in properties {
                strict_schema(field);
                if !is_required(&required, name) {
                    *field = json!({"anyOf": [field, {"type": "null"}]});
                }
                keys.push(name.clone());
            }
        }
        schema["required"] = json!(keys);
        schema["additionalProperties"] = json!(false);
    }
}

fn is_required(required: &Value, name: &str) -> bool {
    required
        .as_array()
        .is_some_and(|keys| keys.iter().any(|key| key == name))
}

/// Restore omission before validation and deserialization (e.g. defaulted bools).
fn restore_optional_fields(schema: &Value, value: &mut Value) {
    if let Some(fields) = value.as_object_mut()
        && let Some(properties) = schema["properties"].as_object()
    {
        for (name, field) in properties {
            if let Some(v) = fields.get_mut(name) {
                if v.is_null() && !is_required(&schema["required"], name) {
                    fields.remove(name);
                } else {
                    restore_optional_fields(field, v);
                }
            }
        }
    } else if let Some(items) = value.as_array_mut() {
        for item in items {
            restore_optional_fields(&schema["items"], item);
        }
    }
}

fn write_schema(source: &str) -> std::io::Result<NamedTempFile> {
    let mut wire: Value = serde_json::from_str(source)?;
    strict_schema(&mut wire);
    let mut file = tempfile::Builder::new()
        .prefix("hallmark-codex-")
        .suffix(".json")
        .tempfile()?;
    serde_json::to_writer(&mut file, &wire)?;
    Ok(file)
}

/// Builds `codex exec` arguments.
pub fn args(req: &RunRequest, prompt: &str, schema_path: Option<&Path>) -> Vec<String> {
    let mut a = vec!["exec".into(), "--json".into()];
    if let Some(m) = &req.model
        && !m.trim().is_empty()
    {
        a.extend(["--model".into(), m.clone()]);
    }
    let sandbox = if req.sandbox_off {
        "danger-full-access"
    } else if req.read_only {
        "read-only"
    } else {
        "workspace-write"
    };
    a.extend(["--sandbox".into(), sandbox.into()]);
    // A foundation run installs from its stack's registries (ADR 0080).
    // `workspace-write` blocks the network and writes outside the worktree.
    if sandbox == "workspace-write" {
        if req.open_network && !req.codex_requires_consent() {
            a.extend([
                "-c".into(),
                "sandbox_workspace_write.network_access=true".into(),
            ]);
        }
        if !req.writable.is_empty() {
            let home = dirs::home_dir();
            let roots: Vec<String> = req
                .writable
                .iter()
                .map(|p| match (&home, p.strip_prefix("~/")) {
                    (Some(h), Some(rest)) => crate::paths::display(&h.join(rest)),
                    _ => p.clone(),
                })
                .collect();
            // A JSON array of strings is a TOML one too.
            a.extend([
                "-c".into(),
                format!("sandbox_workspace_write.writable_roots={}", json!(roots)),
            ]);
        }
    }
    a.extend(["--cd".into(), crate::paths::display(&req.cwd)]);
    if let Some(sp) = schema_path {
        a.extend(["--output-schema".into(), crate::paths::display(sp)]);
    }
    if prompt.len() > ARG_PROMPT_MAX {
        a.push("-".into());
    } else {
        a.push(prompt.to_string());
    }
    a
}

pub fn run(req: &RunRequest) -> RunOutcome {
    run_with_bin(req, &Tool::Codex.command())
}

fn run_with_bin(req: &RunRequest, bin: &str) -> RunOutcome {
    let prompt = compose_prompt(req, false);
    let via_stdin = prompt.len() > ARG_PROMPT_MAX;
    let start = Instant::now();
    let ms = |s: Instant| s.elapsed().as_millis() as u64;

    // Write `--output-schema` to a unique temporary file removed on drop.
    let schema_file = match req.json_schema.as_deref().map(write_schema).transpose() {
        Ok(file) => file,
        Err(e) => {
            return failed_with_stream(
                req,
                Failure::Error {
                    message: format!("could not prepare Codex output schema: {e}"),
                },
                String::new(),
                String::new(),
                ms(start),
            );
        }
    };

    let argv = args(req, &prompt, schema_file.as_ref().map(|t| t.path()));
    let mut cmd = crate::process::command(bin);
    cmd.args(&argv)
        .current_dir(&req.cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if via_stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    for k in &req.env_remove {
        cmd.env_remove(k);
    }
    for (k, v) in &req.env {
        cmd.env(k, v);
    }

    let mut child = match spawn_group(&mut cmd) {
        Ok(c) => c,
        Err(e) => {
            return failed_with_stream(
                req,
                Failure::Error {
                    message: format!("could not run {bin}: {e}"),
                },
                String::new(),
                String::new(),
                ms(start),
            );
        }
    };

    if via_stdin && let Some(mut stdin) = child.stdin() {
        let body = prompt.clone();
        std::thread::spawn(move || {
            let _ = stdin.write_all(body.as_bytes());
        });
    }

    let waited = wait_output(child, req);

    let elapsed = ms(start);
    let waited = match waited {
        Ok(w) => w,
        Err(e) => {
            return failed_with_stream(
                req,
                Failure::Error {
                    message: format!("could not wait for {bin}: {e}"),
                },
                String::new(),
                String::new(),
                elapsed,
            );
        }
    };

    let stdout = String::from_utf8_lossy(&waited.output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&waited.output.stderr).into_owned();
    let outcome = waited.mark(parse_events(
        req,
        &stdout,
        &stderr,
        waited.output.status.code(),
        elapsed,
    ));
    write_stream_file(req, &outcome);
    outcome
}

/// Parses `codex exec --json` JSONL events into a normalized [`RunOutcome`].
pub fn parse_events(
    req: &RunRequest,
    stdout: &str,
    stderr: &str,
    exit_code: Option<i32>,
    duration_ms: u64,
) -> RunOutcome {
    let model = req.model.clone().unwrap_or_else(|| "gpt-5".into());
    let mut session_id: Option<String> = None;
    let mut last_message = String::new();
    let mut input_tokens = 0u64;
    let mut output_tokens = 0u64;
    let mut cache_read_tokens = 0u64;
    let mut turns = 0u32;
    let mut error_msg: Option<String> = None;
    let mut trace_lines = Vec::new();
    let mut saw_json = false;

    trace_lines.push(trace_init(&model, &req.cwd, None));

    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        saw_json = true;
        match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "thread.started" => {
                session_id = v.get("thread_id").and_then(Value::as_str).map(String::from);
            }
            "item.completed" => {
                if let Some(item) = v.get("item") {
                    match item.get("type").and_then(Value::as_str).unwrap_or("") {
                        "agent_message" => {
                            if let Some(text) = item.get("text").and_then(Value::as_str) {
                                last_message = text.to_string();
                                trace_lines.push(trace_text(text, session_id.as_deref()));
                            }
                        }
                        "command_execution" => {
                            let cmd = item.get("command").and_then(Value::as_str).unwrap_or("");
                            trace_lines.push(trace_tool(
                                "Bash",
                                json!({"command": cmd}),
                                session_id.as_deref(),
                            ));
                            let out = item
                                .get("aggregated_output")
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let failed = item
                                .get("exit_code")
                                .and_then(Value::as_i64)
                                .is_some_and(|c| c != 0);
                            trace_lines.push(trace_tool_result(out, failed, session_id.as_deref()));
                        }
                        _ => {}
                    }
                }
            }
            "turn.completed" => {
                turns += 1;
                if let Some(u) = v.get("usage") {
                    let raw_in = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
                    let cached = u
                        .get("cached_input_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    input_tokens += raw_in.saturating_sub(cached);
                    output_tokens += u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
                    cache_read_tokens += cached;
                }
            }
            "turn.failed" | "error" => {
                error_msg = v
                    .pointer("/error/message")
                    .or_else(|| v.get("message"))
                    .and_then(Value::as_str)
                    .map(String::from);
            }
            _ => {}
        }
    }

    if !saw_json && !stdout.trim().is_empty() {
        last_message = stdout.trim().to_string();
    }

    let ok_exit = exit_code == Some(0) && error_msg.is_none();
    let combined_err = format!(
        "{} {} {stderr}",
        error_msg.as_deref().unwrap_or(""),
        last_message
    );
    if !ok_exit && let Some(until) = rate_limit(&combined_err) {
        let pr = build_print_result(
            &model,
            session_id,
            Some(combined_err.trim().to_string()),
            None,
            input_tokens,
            output_tokens,
            cache_read_tokens,
            0,
            None,
            (turns > 0).then_some(turns),
            duration_ms,
            true,
            "error_rate_limit",
            &req.prices,
        );
        trace_lines.push(trace_result(&pr));
        return RunOutcome {
            result: Some(pr),
            raw: format!("{}\n", trace_lines.join("\n")),
            stderr: stderr.to_string(),
            exit_code,
            duration_ms,
            failure: Some(Failure::RateLimited { until }),
            left_running: None,
        };
    }

    let mut structured = None;
    let mut failure = None;
    if !ok_exit {
        let detail = error_msg.as_deref().unwrap_or(stderr.trim());
        if detail.to_ascii_lowercase().contains("model") && input_tokens == 0 && output_tokens == 0
        {
            failure = Some(Failure::ModelUnavailable {
                model: model.clone(),
            });
        } else {
            failure = Some(Failure::Error {
                message: format!("codex exec failed: {}", crate::output::clip(detail, 200)),
            });
        }
    } else if let Some(schema_str) = &req.json_schema {
        structured = schema::extract_json(&last_message).and_then(|mut value| {
            let original: Value = serde_json::from_str(schema_str).ok()?;
            restore_optional_fields(&original, &mut value);
            schema::validate(&original, &value).ok()?;
            Some(value)
        });
        if structured.is_none() {
            failure = Some(Failure::NoStructuredOutput);
        }
    }

    let is_err = failure.is_some();
    let pr = build_print_result(
        &model,
        session_id,
        (!last_message.is_empty()).then_some(last_message),
        structured,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        0,
        None,
        (turns > 0).then_some(turns),
        duration_ms,
        is_err,
        if is_err { "error" } else { "success" },
        &req.prices,
    );
    trace_lines.push(trace_result(&pr));
    RunOutcome {
        result: Some(pr),
        raw: format!("{}\n", trace_lines.join("\n")),
        stderr: stderr.to_string(),
        exit_code,
        duration_ms,
        failure,
        left_running: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn strict_verdict_round_trips_optional_fields() {
        let source = crate::plugin::file("schemas/verdict.json");
        let file = write_schema(source).unwrap();
        let wire: Value = serde_json::from_slice(&std::fs::read(file.path()).unwrap()).unwrap();
        assert!(is_required(&wire["required"], "needs_person"));
        assert_eq!(
            wire["properties"]["needs_person"]["anyOf"][1]["type"],
            "null"
        );
        let finding = &wire["properties"]["findings"]["items"];
        assert!(is_required(&finding["required"], "pre_existing"));
        assert_eq!(finding["properties"]["lens"]["type"], "string");
        let original: Value = serde_json::from_str(source).unwrap();
        let mut reply = original["examples"][0].clone();
        reply["needs_person"] = Value::Null;
        reply["findings"][0]["pre_existing"] = Value::Null;
        reply["prior"][0]["note"] = Value::Null;
        reply["learnings"][0]["note"] = json!("Still applies");
        let req = RunRequest {
            json_schema: Some(source.into()),
            ..Default::default()
        };
        let parse = |v: &Value| {
            let event = json!({"type":"item.completed","item":{"type":"agent_message","text":v.to_string()}});
            parse_events(&req, &event.to_string(), "", Some(0), 1)
        };
        let out = parse(&reply);
        let result = out.structured().unwrap();
        assert!(result.get("needs_person").is_none());
        assert!(result["findings"][0].get("pre_existing").is_none());
        assert!(result["prior"][0].get("note").is_none());
        assert_eq!(result["learnings"][0]["note"], "Still applies");
        reply["summary"] = Value::Null;
        assert_eq!(parse(&reply).failure, Some(Failure::NoStructuredOutput));
    }

    #[cfg(unix)]
    #[test]
    fn launches_with_a_strict_schema_and_fails_closed_before_spawn() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join("stub");
        std::fs::write(
            &cli,
            r#"#!/bin/sh
while [ "$#" -gt 0 ]; do
  if [ "$1" = --output-schema ]; then cp "$2" captured; exit $?; fi
  shift
done
touch missing
exit 1
"#,
        )
        .unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut req = RunRequest {
            cwd: dir.path().into(),
            read_only: true,
            json_schema: Some(crate::plugin::file("schemas/verdict.json").into()),
            ..Default::default()
        };
        let bin = cli.to_str().unwrap();
        run_with_bin(&req, bin);
        let captured = dir.path().join("captured");
        let schema: Value = serde_json::from_slice(&std::fs::read(&captured).unwrap()).unwrap();
        assert!(schema.get("examples").is_none());
        assert!(is_required(&schema["required"], "needs_person"));
        std::fs::remove_file(&captured).unwrap();
        req.json_schema = Some("{".into());
        assert!(matches!(
            run_with_bin(&req, bin).failure,
            Some(Failure::Error { .. })
        ));
        assert!(!captured.exists() && !dir.path().join("missing").exists());
    }

    #[test]
    fn parses_codex_jsonl_and_validates_schema() {
        let req = RunRequest {
            role: "reviewer".into(),
            room: "assay".into(),
            model: Some("gpt-5".into()),
            read_only: true,
            json_schema: Some(
                r#"{"type":"object","required":["verdict"],"properties":{"verdict":{"type":"string"}}}"#
                    .into(),
            ),
            cwd: PathBuf::from("/tmp/repo"),
            ..Default::default()
        };
        let events = concat!(
            r#"{"type":"thread.started","thread_id":"thr-1"}"#,
            "\n",
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"git diff","aggregated_output":"+hi","exit_code":0}}"#,
            "\n",
            r#"{"type":"item.completed","item":{"type":"agent_message","text":"{\"verdict\":\"approve\"}"}}"#,
            "\n",
            r#"{"type":"turn.completed","usage":{"input_tokens":800,"cached_input_tokens":200,"output_tokens":150}}"#,
            "\n"
        );
        let o = parse_events(&req, events, "", Some(0), 1800);
        assert!(o.failure.is_none(), "{:?}", o.failure);
        assert_eq!(o.session_id(), Some("thr-1"));
        assert_eq!(o.structured().unwrap()["verdict"], "approve");
        let u = o.result.as_ref().unwrap().usage("assay", "reviewer");
        assert_eq!(u[0].input_tokens, 600);
        assert_eq!(u[0].cache_read_tokens, 200);
        assert!(u[0].cost_usd > 0.0);

        // Rate limit and schema mismatch are classified cleanly.
        let rl = parse_events(
            &req,
            r#"{"type":"turn.failed","error":{"message":"rate limit exceeded"}}"#,
            "",
            Some(1),
            100,
        );
        assert!(matches!(rl.failure, Some(Failure::RateLimited { .. })));

        let bad_schema = parse_events(
            &req,
            r#"{"type":"item.completed","item":{"type":"agent_message","text":"{\"wrong\":1}"}}"#,
            "",
            Some(0),
            100,
        );
        assert_eq!(bad_schema.failure, Some(Failure::NoStructuredOutput));
    }

    #[test]
    fn codex_args_select_sandbox_by_access() {
        let read_req = RunRequest {
            read_only: true,
            cwd: PathBuf::from("/tmp/repo"),
            ..Default::default()
        };
        assert!(args(&read_req, "hi", None).contains(&"read-only".to_string()));
        let write_req = RunRequest {
            read_only: false,
            cwd: PathBuf::from("/tmp/repo"),
            ..Default::default()
        };
        assert!(args(&write_req, "hi", None).contains(&"workspace-write".to_string()));
    }

    #[test]
    fn only_a_foundation_run_gets_the_network_and_its_caches() {
        let ordinary = || RunRequest {
            cwd: PathBuf::from("/tmp/repo"),
            sandbox: Some(crate::config::Sandbox {
                domains: vec!["registry.npmjs.org".into()],
                ..Default::default()
            }),
            ..Default::default()
        };
        let plain = args(&ordinary(), "hi", None);
        assert!(!plain.contains(&"-c".to_string()), "{plain:?}");

        let mut foundation = ordinary();
        crate::runner::allow_domains(&mut foundation, &["registry.npmjs.org".into()]);
        assert!(!args(&foundation, "hi", None).contains(&"-c".to_string()));
        foundation.sandbox.as_mut().unwrap().allow_codex_foundation = true;
        crate::runner::allow_paths(&mut foundation, &["~/.npm".into()]);
        let got = args(&foundation, "hi", None);
        assert!(got.contains(&"sandbox_workspace_write.network_access=true".to_string()));
        let npm = crate::paths::display(&dirs::home_dir().unwrap().join(".npm"));
        let roots = format!("sandbox_workspace_write.writable_roots={}", json!([npm]));
        assert!(got.contains(&roots), "{got:?}");

        // A stack with no registries opens nothing.
        let mut none = ordinary();
        crate::runner::allow_domains(&mut none, &[]);
        assert!(!args(&none, "hi", None).contains(&"-c".to_string()));

        foundation.read_only = true;
        assert!(!args(&foundation, "hi", None).contains(&"-c".to_string()));
    }
}

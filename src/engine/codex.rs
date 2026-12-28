//! OpenAI Codex CLI (`codex exec`) engine adapter (ADR 0078).
//!
//! Runs `codex exec --json` in read-only or workspace-write sandbox mode,
//! writes any JSON Schema to a temporary file passed via `--output-schema`,
//! parses Codex JSONL events into Hallmark trace lines, and validates the
//! structured result against the schema.

use std::io::Write;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

use serde_json::{Value, json};

use crate::config::Tool;
use crate::engine::antigravity::{failed_with_stream, wait_output, write_stream_file};
use crate::engine::{
    build_print_result, compose_prompt, schema, trace_init, trace_result, trace_text, trace_tool,
    trace_tool_result,
};
use crate::runner::{Failure, RunOutcome, RunRequest, rate_limit};

const ARG_PROMPT_MAX: usize = 16_000;

/// Builds `codex exec` arguments.
pub fn args(req: &RunRequest, prompt: &str, schema_path: Option<&PathBuf>) -> Vec<String> {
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
    let bin = Tool::Codex.command();
    let prompt = compose_prompt(req, false);
    let via_stdin = prompt.len() > ARG_PROMPT_MAX;
    let start = Instant::now();
    let ms = |s: Instant| s.elapsed().as_millis() as u64;

    // Write `--output-schema` to a unique temporary file removed on drop.
    let schema_file = req.json_schema.as_ref().and_then(|s| {
        let dir = std::env::temp_dir();
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let name = format!("hallmark-codex-schema-{}-{seq}.json", std::process::id());
        let p = dir.join(name);
        std::fs::write(&p, s).ok().map(|()| TempFile(p))
    });

    let argv = args(req, &prompt, schema_file.as_ref().map(|t| &t.0));
    let mut cmd = crate::process::command(&bin);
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

    let mut child = match cmd.spawn() {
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

    if via_stdin && let Some(mut stdin) = child.stdin.take() {
        let body = prompt.clone();
        std::thread::spawn(move || {
            let _ = stdin.write_all(body.as_bytes());
        });
    }

    let waited = if req.timeout_secs == 0 {
        child.wait_with_output().map(Some)
    } else {
        wait_output(child, Duration::from_secs(req.timeout_secs))
    };

    let elapsed = ms(start);
    let output = match waited {
        Ok(Some(o)) => o,
        Ok(None) => {
            return failed_with_stream(
                req,
                Failure::Timeout,
                String::new(),
                String::new(),
                elapsed,
            );
        }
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

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let outcome = parse_events(req, &stdout, &stderr, output.status.code(), elapsed);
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
        structured = schema::extract_json(&last_message);
        if let Some(ref val) = structured {
            if let Ok(schema_val) = serde_json::from_str::<Value>(schema_str)
                && schema::validate(&schema_val, val).is_err()
            {
                structured = None;
                failure = Some(Failure::NoStructuredOutput);
            }
        } else {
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
    }
}

struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}

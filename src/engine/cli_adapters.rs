//! Additional subscription CLI engine adapters:
//! - `gemini` (Google Gemini CLI: `gemini -p ... --output-format json`)
//! - `opencode` (OpenCode CLI: `opencode run --format json ...`)
//! - `custom` (`[engines.custom.<name>]`, for any other subscription CLI such
//!   as Grok Build or internal company wrappers)

use std::io::Write;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

use serde_json::Value;

use crate::config::{CustomEngine, CustomOutputMode, CustomPromptMode, Tool};
use crate::engine::antigravity::{failed_with_stream, wait_output, write_stream_file};
use crate::engine::{
    build_print_result, compose_prompt, schema, trace_init, trace_result, trace_text,
};
use crate::runner::{Failure, RunOutcome, RunRequest, rate_limit};

const ARG_PROMPT_MAX: usize = 16_000;

/// Runs Google Gemini CLI (`gemini -p`).
pub fn run_gemini(req: &RunRequest) -> RunOutcome {
    let bin = Tool::Gemini.command();
    let prompt = compose_prompt(req, req.json_schema.is_some());
    let via_stdin = prompt.len() > ARG_PROMPT_MAX;
    let mut argv = vec!["--output-format".into(), "json".into()];
    if let Some(m) = &req.model
        && !m.trim().is_empty()
    {
        argv.extend(["--model".into(), m.clone()]);
    }
    if !req.sandbox_off {
        argv.push("--sandbox".into());
    }
    if !via_stdin {
        argv.extend(["-p".into(), prompt.clone()]);
    } else {
        argv.push("-p".into());
        argv.push(String::new());
    }
    run_cli_and_parse(
        req,
        &bin,
        &argv,
        via_stdin.then_some(&prompt),
        "gemini",
        CustomOutputMode::Json,
    )
}

/// Runs OpenCode CLI (`opencode run --format json`).
pub fn run_opencode(req: &RunRequest) -> RunOutcome {
    let bin = Tool::OpenCode.command();
    let prompt = compose_prompt(req, req.json_schema.is_some());
    let via_stdin = prompt.len() > ARG_PROMPT_MAX;
    let mut argv = vec!["run".into(), "--format".into(), "json".into()];
    if let Some(m) = &req.model
        && !m.trim().is_empty()
    {
        argv.extend(["--model".into(), m.clone()]);
    }
    if !via_stdin {
        argv.push(prompt.clone());
    }
    run_cli_and_parse(
        req,
        &bin,
        &argv,
        via_stdin.then_some(&prompt),
        "opencode",
        CustomOutputMode::Json,
    )
}

/// Runs a user-defined `[engines.custom.<name>]` subscription CLI.
pub fn run_custom(req: &RunRequest, name: &str, cfg: &CustomEngine) -> RunOutcome {
    if !req.read_only && !cfg.sandbox && !req.sandbox_off {
        return failed_with_stream(
            req,
            Failure::Error {
                message: format!(
                    "custom engine `{name}` has sandbox = false and cannot run write role `{}`; \
                     set `[engines.custom.{name}] sandbox = true` or `[sandbox] mode = \"off\"`",
                    req.role
                ),
            },
            String::new(),
            String::new(),
            0,
        );
    }
    if cfg.command.trim().is_empty() {
        return failed_with_stream(
            req,
            Failure::Error {
                message: format!("custom engine `{name}` has an empty `command`"),
            },
            String::new(),
            String::new(),
            0,
        );
    }
    let prompt = compose_prompt(req, req.json_schema.is_some());
    let tmp_dir = std::env::temp_dir();
    let pid = std::process::id();
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let safe_name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let schema_file = req.json_schema.as_ref().and_then(|s| {
        let p = tmp_dir.join(format!(
            "hallmark-custom-{safe_name}-{pid}-{seq}-schema.json"
        ));
        std::fs::write(&p, s).ok().map(|()| Cleanup(p))
    });
    let system_file = req.system_prompt.as_ref().and_then(|s| {
        let p = tmp_dir.join(format!("hallmark-custom-{safe_name}-{pid}-{seq}-system.md"));
        std::fs::write(&p, s).ok().map(|()| Cleanup(p))
    });

    let model = req.model.as_deref().unwrap_or("");
    let cwd = crate::paths::display(&req.cwd);
    let sf = schema_file
        .as_ref()
        .map(|f| crate::paths::display(&f.0))
        .unwrap_or_default();
    let sysf = system_file
        .as_ref()
        .map(|f| crate::paths::display(&f.0))
        .unwrap_or_default();

    let mut had_prompt_placeholder = false;
    let mut argv: Vec<String> = cfg
        .args
        .iter()
        .map(|arg| {
            if arg.contains("{prompt}") {
                had_prompt_placeholder = true;
            }
            arg.replace("{prompt}", &prompt)
                .replace("{model}", model)
                .replace("{cwd}", &cwd)
                .replace("{schema_file}", &sf)
                .replace("{system_file}", &sysf)
                .replace("{role}", &req.role)
        })
        .collect();

    let via_stdin = cfg.prompt_mode == CustomPromptMode::Stdin || prompt.len() > ARG_PROMPT_MAX;
    if !via_stdin && !had_prompt_placeholder {
        argv.push(prompt.clone());
    }

    let label = format!("custom:{name}");
    run_cli_and_parse(
        req,
        &cfg.command,
        &argv,
        via_stdin.then_some(&prompt),
        &label,
        cfg.output_mode,
    )
}

fn run_cli_and_parse(
    req: &RunRequest,
    bin: &str,
    argv: &[String],
    stdin_body: Option<&String>,
    label: &str,
    output_mode: CustomOutputMode,
) -> RunOutcome {
    let start = Instant::now();
    let ms = |s: Instant| s.elapsed().as_millis() as u64;

    let mut cmd = crate::process::command(bin);
    cmd.args(argv)
        .current_dir(&req.cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if stdin_body.is_some() {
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

    if let Some(body) = stdin_body
        && let Some(mut stdin) = child.stdin.take()
    {
        let owned = body.clone();
        std::thread::spawn(move || {
            let _ = stdin.write_all(owned.as_bytes());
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
    let outcome = parse_generic_output(
        req,
        &stdout,
        &stderr,
        output.status.code(),
        elapsed,
        label,
        output_mode,
    );
    write_stream_file(req, &outcome);
    outcome
}

/// Parses JSON, JSONL, or plain text stdout from `gemini`, `opencode`, or a
/// custom CLI into a normalized [`RunOutcome`].
pub fn parse_generic_output(
    req: &RunRequest,
    stdout: &str,
    stderr: &str,
    exit_code: Option<i32>,
    duration_ms: u64,
    label: &str,
    output_mode: CustomOutputMode,
) -> RunOutcome {
    let model = req.model.clone().unwrap_or_else(|| label.to_string());
    let mut session_id: Option<String> = None;
    let mut text = String::new();
    let mut structured: Option<Value> = None;
    let mut input_tokens = 0u64;
    let mut output_tokens = 0u64;
    let mut cache_read_tokens = 0u64;
    let mut reported_cost: Option<f64> = None;

    if output_mode == CustomOutputMode::Text {
        text = stdout.trim().to_string();
    } else if let Ok(v) = serde_json::from_str::<Value>(stdout.trim())
        && v.is_object()
    {
        absorb_json_object(
            &v,
            &mut session_id,
            &mut text,
            &mut structured,
            &mut input_tokens,
            &mut output_tokens,
            &mut cache_read_tokens,
            &mut reported_cost,
        );
    } else {
        let mut saw_any_json = false;
        for line in stdout.lines() {
            let t = line.trim();
            if t.starts_with('{')
                && let Ok(v) = serde_json::from_str::<Value>(t)
                && v.is_object()
            {
                saw_any_json = true;
                absorb_json_object(
                    &v,
                    &mut session_id,
                    &mut text,
                    &mut structured,
                    &mut input_tokens,
                    &mut output_tokens,
                    &mut cache_read_tokens,
                    &mut reported_cost,
                );
            }
        }
        if !saw_any_json {
            text = stdout.trim().to_string();
        }
    }

    let mut trace_lines = vec![trace_init(&model, &req.cwd, session_id.as_deref())];
    if !text.trim().is_empty() {
        trace_lines.push(trace_text(&text, session_id.as_deref()));
    }

    let ok_exit = exit_code == Some(0);
    let combined_err = format!("{text} {stderr}");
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
            reported_cost,
            Some(1),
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

    let mut failure = None;
    if !ok_exit {
        let detail = if !stderr.trim().is_empty() {
            stderr.trim()
        } else {
            text.trim()
        };
        if detail.to_ascii_lowercase().contains("model") && input_tokens == 0 && output_tokens == 0
        {
            failure = Some(Failure::ModelUnavailable {
                model: model.clone(),
            });
        } else {
            failure = Some(Failure::Error {
                message: format!("{label} failed: {}", crate::output::clip(detail, 200)),
            });
        }
    } else if let Some(schema_str) = &req.json_schema {
        if structured.is_none() {
            structured = schema::extract_json(&text).or_else(|| schema::extract_json(stdout));
        }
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
        (!text.is_empty()).then_some(text),
        structured,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        0,
        reported_cost,
        Some(1),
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

#[allow(clippy::too_many_arguments)]
fn absorb_json_object(
    v: &Value,
    session_id: &mut Option<String>,
    text: &mut String,
    structured: &mut Option<Value>,
    input_tokens: &mut u64,
    output_tokens: &mut u64,
    cache_read_tokens: &mut u64,
    reported_cost: &mut Option<f64>,
) {
    if session_id.is_none() {
        *session_id = v
            .get("session_id")
            .or_else(|| v.get("sessionID"))
            .or_else(|| v.get("conversation_id"))
            .and_then(Value::as_str)
            .map(String::from);
    }
    if let Some(so) = v.get("structured_output")
        && so.is_object()
    {
        *structured = Some(so.clone());
    }
    // Extract response text across Gemini CLI, OpenCode, and generic JSON shapes.
    if let Some(s) = v
        .get("response")
        .or_else(|| v.get("result"))
        .or_else(|| v.get("text"))
        .or_else(|| v.pointer("/part/text"))
        .and_then(Value::as_str)
        && !s.is_empty()
    {
        if !text.is_empty() && v.pointer("/part/text").is_some() {
            text.push_str(s);
        } else {
            *text = s.to_string();
        }
    }
    if let Some(u) = v.get("usage").or_else(|| v.pointer("/stats/models")) {
        *input_tokens += u
            .get("input_tokens")
            .or_else(|| u.get("prompt_tokens"))
            .or_else(|| u.get("input"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        *output_tokens += u
            .get("output_tokens")
            .or_else(|| u.get("completion_tokens"))
            .or_else(|| u.get("output"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        *cache_read_tokens += u
            .get("cache_read_tokens")
            .or_else(|| u.get("cached_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
    }
    if let Some(c) = v
        .get("total_cost_usd")
        .or_else(|| v.get("cost"))
        .and_then(Value::as_f64)
    {
        *reported_cost = Some(c);
    }
}

struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gemini_cli_and_opencode_json() {
        let req = RunRequest {
            role: "reviewer".into(),
            room: "assay".into(),
            model: Some("gemini-2.5-pro".into()),
            json_schema: Some(
                r#"{"type":"object","required":["ok"],"properties":{"ok":{"type":"boolean"}}}"#
                    .into(),
            ),
            cwd: PathBuf::from("/tmp/repo"),
            ..Default::default()
        };
        let gemini_out = r#"{"session_id":"g-1","response":"```json\n{\"ok\":true}\n```","usage":{"input_tokens":500,"output_tokens":100}}"#;
        let o = parse_generic_output(
            &req,
            gemini_out,
            "",
            Some(0),
            900,
            "gemini",
            CustomOutputMode::Json,
        );
        assert!(o.failure.is_none(), "{:?}", o.failure);
        assert_eq!(o.structured().unwrap()["ok"], true);
        assert_eq!(o.session_id(), Some("g-1"));

        let opencode_out = concat!(
            r#"{"type":"text","sessionID":"oc-7","part":{"text":"{\"ok\": true}"}}"#,
            "\n",
            r#"{"type":"step_finish","sessionID":"oc-7","cost":0.012,"usage":{"input":400,"output":80}}"#,
            "\n"
        );
        let o2 = parse_generic_output(
            &req,
            opencode_out,
            "",
            Some(0),
            700,
            "opencode",
            CustomOutputMode::Json,
        );
        assert!(o2.failure.is_none(), "{:?}", o2.failure);
        assert_eq!(o2.structured().unwrap()["ok"], true);
        assert_eq!(o2.result.as_ref().unwrap().total_cost_usd, Some(0.012));

        // Text mode preserves raw JSON output even without wrapper fields.
        let text_req = RunRequest {
            role: "builder".into(),
            room: "build".into(),
            cwd: PathBuf::from("/tmp/repo"),
            ..Default::default()
        };
        let t = parse_generic_output(
            &text_req,
            r#"{"custom":"payload"}"#,
            "",
            Some(0),
            100,
            "custom:t",
            CustomOutputMode::Text,
        );
        assert_eq!(
            t.result.as_ref().and_then(|r| r.result.as_deref()),
            Some(r#"{"custom":"payload"}"#)
        );

        // Rate limit and error paths.
        let rl = parse_generic_output(
            &req,
            "",
            "rate limit exceeded",
            Some(1),
            100,
            "gemini",
            CustomOutputMode::Json,
        );
        assert!(matches!(rl.failure, Some(Failure::RateLimited { .. })));
    }

    #[test]
    fn custom_engine_refuses_unsandboxed_write_role() {
        let req = RunRequest {
            role: "fixer".into(),
            read_only: false,
            sandbox_off: false,
            ..Default::default()
        };
        let cfg = CustomEngine {
            command: "echo".into(),
            sandbox: false,
            ..Default::default()
        };
        let o = run_custom(&req, "mycli", &cfg);
        assert!(matches!(o.failure, Some(Failure::Error { .. })));
    }
}

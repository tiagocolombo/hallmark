//! Built-in direct API engine for read-only roles (ADR 0078).
//!
//! Uses `ureq` (already in `Cargo.toml`) to talk directly to:
//! - OpenAI Chat Completions (OpenAI, OpenRouter, Ollama, LM Studio, vLLM,
//!   xAI/Grok, Groq, DeepSeek, or any `[engines.providers.<name>]` with
//!   `kind = "openai_compatible"`),
//! - Anthropic Messages API (`kind = "anthropic"`),
//! - Google Gemini `generateContent` API (`kind = "gemini"`).
//!
//! Provides a small, strictly confined read-only tool loop (`read_file`,
//! `list_files`, `search_files`, `git_read`) so read roles (reviewer, intake,
//! librarian, verifier, security) can inspect the repository safely without
//! writing files or executing arbitrary shell commands.
//!
//! Write roles (`fixer`, `builder`) are refused on `api` engines unless
//! `[sandbox] mode = "off"` is explicitly configured.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::config::{ApiKind, ApiProvider};
use crate::engine::antigravity::{failed_with_stream, write_stream_file};
use crate::engine::{
    build_print_result, keys, lookup_provider, schema, trace_init, trace_result, trace_text,
    trace_tool, trace_tool_result,
};
use crate::runner::{Failure, RunOutcome, RunRequest, rate_limit};

const DEFAULT_MAX_TURNS: u32 = 16;
const MAX_TOOL_OUTPUT_CHARS: usize = 24_000;
const ALLOWED_GIT_READ: &[&str] = &[
    "diff",
    "status",
    "log",
    "show",
    "rev-parse",
    "merge-base",
    "ls-files",
    "blame",
];

/// The generic `api` engine accepts a provider/model prefix.
pub(crate) fn provider_name(model: &str, config: &crate::config::Config) -> String {
    model
        .split_once('/')
        .map(|(prefix, _)| prefix.trim().to_ascii_lowercase())
        .filter(|prefix| lookup_provider(prefix, config).is_some())
        .unwrap_or_else(|| "openai".into())
}

/// Whether a run refuses to start without an API key: the provider names one
/// and isn't served over this machine's loopback.
pub(crate) fn needs_key(provider: &ApiProvider) -> bool {
    let loopback = provider.base_url.parse::<ureq::http::Uri>().is_ok_and(|u| {
        u.scheme_str() == Some("http")
            && u.host().is_some_and(|h| {
                h.eq_ignore_ascii_case("localhost") || h == "127.0.0.1" || h == "[::1]"
            })
    });
    provider.api_key_env.is_some() && !loopback
}

pub fn run(req: &RunRequest, engine_name: &str) -> RunOutcome {
    let start = Instant::now();
    let ms = |s: Instant| s.elapsed().as_millis() as u64;

    if !req.read_only && !req.sandbox_off {
        return failed_with_stream(
            req,
            Failure::Error {
                message: format!(
                    "direct API engine `{engine_name}` is confined to read-only roles; \
                     use a sandboxed CLI engine (`claude`, `antigravity`, `codex`) for `{}` \
                     or set `[sandbox] mode = \"off\"` explicitly",
                    req.role
                ),
            },
            String::new(),
            String::new(),
            0,
        );
    }

    // Resolve the API provider configuration and strip first-party provider
    // prefixes when `engine = "api"` (for example `google/gemini-2.5-pro` ->
    // provider `google`, model `gemini-2.5-pro`), while preserving
    // `vendor/model` paths for OpenRouter.
    let mut explicit_model = req.model.clone().filter(|m| !m.trim().is_empty());
    let mut config_stub = crate::config::Config::default();
    config_stub.engines.providers = req.providers.clone();
    let provider_key = if engine_name.eq_ignore_ascii_case("api") {
        let model = explicit_model.as_deref().unwrap_or_default();
        let name = provider_name(model, &config_stub);
        if let Some((prefix, rest)) = model.split_once('/')
            && prefix.trim().eq_ignore_ascii_case(&name)
            && name != "openrouter"
            && !rest.trim().is_empty()
        {
            explicit_model = Some(rest.trim().to_string());
        }
        name
    } else {
        engine_name.to_string()
    };

    let Some(provider) = lookup_provider(&provider_key, &config_stub) else {
        return failed_with_stream(
            req,
            Failure::Error {
                message: format!(
                    "unknown engine or API provider `{engine_name}`; configure \
                     `[engines.providers.{engine_name}]` in .hallmark.toml"
                ),
            },
            String::new(),
            String::new(),
            0,
        );
    };

    let model = explicit_model
        .or_else(|| provider.default_model.clone())
        .unwrap_or_else(|| "gpt-5".into());

    let api_key = keys::resolve(&provider_key, &provider).map(|(k, _)| k);
    if needs_key(&provider) && api_key.is_none() {
        let env_hint = provider.api_key_env.as_deref().unwrap_or("API key");
        return failed_with_stream(
            req,
            Failure::Error {
                message: format!(
                    "no API key for provider `{provider_key}`: set {env_hint} or run \
                     `hall engines key set {provider_key}`"
                ),
            },
            String::new(),
            String::new(),
            0,
        );
    }

    let timeout = if req.timeout_secs == 0 {
        Duration::from_secs(120)
    } else {
        Duration::from_secs(req.timeout_secs)
    };
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .build()
        .new_agent();

    let mut trace_lines = vec![trace_init(&model, &req.cwd, None)];
    let max_turns = provider.max_turns.unwrap_or(DEFAULT_MAX_TURNS).max(1);
    let system_prompt = build_system_prompt(req);
    let schema_val = req
        .json_schema
        .as_deref()
        .and_then(|s| serde_json::from_str::<Value>(s).ok());

    let res = match provider.kind {
        ApiKind::OpenaiCompatible => run_openai_loop(
            &agent,
            &provider,
            api_key.as_deref(),
            &model,
            &system_prompt,
            req,
            schema_val.as_ref(),
            max_turns,
            &mut trace_lines,
        ),
        ApiKind::Anthropic => run_anthropic_loop(
            &agent,
            &provider,
            api_key.as_deref(),
            &model,
            &system_prompt,
            req,
            schema_val.as_ref(),
            max_turns,
            &mut trace_lines,
        ),
        ApiKind::Gemini => run_gemini_loop(
            &agent,
            &provider,
            api_key.as_deref(),
            &model,
            &system_prompt,
            req,
            schema_val.as_ref(),
            max_turns,
            &mut trace_lines,
        ),
    };

    let duration_ms = ms(start);
    let outcome = match res {
        Ok(ok) => {
            let mut failure = None;
            let mut structured = ok.structured;
            if let Some(ref sv) = schema_val {
                if structured.is_none() {
                    structured = schema::extract_json(&ok.text);
                }
                if let Some(ref v) = structured {
                    if schema::validate(sv, v).is_err() {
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
                None,
                (!ok.text.is_empty()).then_some(ok.text),
                structured,
                ok.usage.input_tokens,
                ok.usage.output_tokens,
                ok.usage.cache_read_tokens,
                ok.usage.cache_write_tokens,
                None,
                Some(ok.usage.turns),
                duration_ms,
                is_err,
                if is_err { "error" } else { "success" },
                &req.prices,
            );
            trace_lines.push(trace_result(&pr));
            RunOutcome {
                result: Some(pr),
                raw: format!("{}\n", trace_lines.join("\n")),
                stderr: String::new(),
                exit_code: Some(if is_err { 1 } else { 0 }),
                duration_ms,
                failure,
                left_running: None,
            }
        }
        Err(api_err) => {
            let safe_msg = redact_secret(&api_err.message, api_key.as_deref());
            let failure = if api_err.budget_exceeded {
                Failure::Budget
            } else {
                classify_api_error(&safe_msg, &model)
            };
            let pr = build_print_result(
                &model,
                None,
                Some(safe_msg.clone()),
                None,
                api_err.usage.input_tokens,
                api_err.usage.output_tokens,
                api_err.usage.cache_read_tokens,
                api_err.usage.cache_write_tokens,
                None,
                Some(api_err.usage.turns.max(1)),
                duration_ms,
                true,
                if api_err.budget_exceeded {
                    "error_max_budget_usd"
                } else {
                    "error"
                },
                &req.prices,
            );
            trace_lines.push(trace_result(&pr));
            RunOutcome {
                result: Some(pr),
                raw: format!("{}\n", trace_lines.join("\n")),
                stderr: safe_msg,
                exit_code: Some(1),
                duration_ms,
                failure: Some(failure),
                left_running: None,
            }
        }
    };
    write_stream_file(req, &outcome);
    outcome
}

#[derive(Debug, Default, Clone, Copy)]
struct LoopUsage {
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    turns: u32,
}

impl LoopUsage {
    fn over_budget(&self, model: &str, req: &RunRequest) -> bool {
        let Some(cap) = req.max_budget_usd else {
            return false;
        };
        let Some(p) = crate::usage::price_with_overrides(model, &req.prices) else {
            return false;
        };
        let spent = p.cost(
            self.input_tokens,
            self.output_tokens,
            self.cache_read_tokens,
            self.cache_write_tokens,
            0,
        );
        spent >= cap
    }
}

struct LoopOk {
    text: String,
    structured: Option<Value>,
    usage: LoopUsage,
}

struct LoopErr {
    message: String,
    usage: LoopUsage,
    budget_exceeded: bool,
}

impl LoopErr {
    fn msg(message: impl Into<String>, usage: LoopUsage) -> Self {
        LoopErr {
            message: message.into(),
            usage,
            budget_exceeded: false,
        }
    }

    fn budget(usage: LoopUsage, cap: f64) -> Self {
        LoopErr {
            message: format!("exceeded per-run budget cap (${cap:.2})"),
            usage,
            budget_exceeded: true,
        }
    }
}

fn redact_secret(text: &str, secret: Option<&str>) -> String {
    match secret {
        Some(s) if !s.is_empty() => text.replace(s, "[REDACTED]"),
        _ => text.to_string(),
    }
}

fn build_system_prompt(req: &RunRequest) -> String {
    let mut parts = Vec::new();
    if let Some(sys) = &req.system_prompt
        && !sys.trim().is_empty()
    {
        parts.push(sys.trim().to_string());
    }
    parts.push(
        "You have confined read-only tools (`read_file`, `list_files`, `search_files`, `git_read`) \
         to inspect the repository. Never fabricate file contents or line numbers."
            .into(),
    );
    if let Some(s) = &req.json_schema {
        parts.push(format!(
            "When you are done, return ONLY a single valid JSON object matching this JSON Schema \
             (no markdown fences, no commentary):\n{s}"
        ));
    }
    parts.join("\n\n")
}

fn classify_api_error(msg: &str, model: &str) -> Failure {
    if let Some(until) = rate_limit(msg) {
        return Failure::RateLimited { until };
    }
    let lower = msg.to_ascii_lowercase();
    if lower.contains("429") || lower.contains("too many requests") || lower.contains("quota") {
        return Failure::RateLimited { until: None };
    }
    if (lower.contains("404")
        || lower.contains("model_not_found")
        || lower.contains("unknown model"))
        && lower.contains("model")
    {
        return Failure::ModelUnavailable {
            model: model.to_string(),
        };
    }
    Failure::Error {
        message: format!("API request failed: {}", crate::output::clip(msg, 240)),
    }
}

// --- OpenAI-compatible Chat Completions loop --------------------------------

#[allow(clippy::too_many_arguments)]
fn run_openai_loop(
    agent: &ureq::Agent,
    provider: &ApiProvider,
    api_key: Option<&str>,
    model: &str,
    system_prompt: &str,
    req: &RunRequest,
    schema_val: Option<&Value>,
    max_turns: u32,
    trace_lines: &mut Vec<String>,
) -> std::result::Result<LoopOk, LoopErr> {
    let url = format!(
        "{}/chat/completions",
        provider.base_url.trim_end_matches('/')
    );
    let tools = openai_tools();
    let mut messages = vec![
        json!({"role": "system", "content": system_prompt}),
        json!({"role": "user", "content": req.prompt}),
    ];
    let mut usage = LoopUsage::default();
    let mut repaired = false;

    for _ in 0..max_turns {
        usage.turns += 1;
        let mut body = json!({
            "model": model,
            "messages": messages,
            "tools": tools,
        });
        if schema_val.is_some() {
            body["response_format"] = json!({"type": "json_object"});
        }
        let mut call = agent.post(&url).header("Content-Type", "application/json");
        if let Some(k) = api_key {
            call = call.header("Authorization", &format!("Bearer {k}"));
        }
        for (hk, hv) in &provider.headers {
            call = call.header(hk, hv);
        }
        let mut resp = call
            .send_json(&body)
            .map_err(|e| LoopErr::msg(e.to_string(), usage))?;
        let status = resp.status().as_u16();
        let text_body = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| LoopErr::msg(e.to_string(), usage))?;
        if status >= 400 {
            return Err(LoopErr::msg(format!("HTTP {status}: {text_body}"), usage));
        }
        let v: Value = serde_json::from_str(&text_body)
            .map_err(|e| LoopErr::msg(format!("invalid JSON from {url}: {e}"), usage))?;
        if let Some(u) = v.get("usage") {
            let prompt_t = u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0);
            let cached_t = u
                .pointer("/prompt_tokens_details/cached_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            usage.input_tokens += prompt_t.saturating_sub(cached_t);
            usage.output_tokens += u
                .get("completion_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            usage.cache_read_tokens += cached_t;
        }
        let msg = v
            .pointer("/choices/0/message")
            .ok_or_else(|| LoopErr::msg("API response missing choices[0].message", usage))?;
        let content = msg
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !content.trim().is_empty() {
            trace_lines.push(trace_text(&content, None));
        }

        if let Some(tcs) = msg.get("tool_calls").and_then(Value::as_array)
            && !tcs.is_empty()
        {
            if usage.over_budget(model, req) {
                return Err(LoopErr::budget(usage, req.max_budget_usd.unwrap_or(0.0)));
            }
            messages.push(msg.clone());
            for tc in tcs {
                let id = tc.get("id").and_then(Value::as_str).unwrap_or("call");
                let name = tc
                    .pointer("/function/name")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let args_raw = tc
                    .pointer("/function/arguments")
                    .and_then(Value::as_str)
                    .unwrap_or("{}");
                let args_val: Value = serde_json::from_str(args_raw).unwrap_or_else(|_| json!({}));
                trace_lines.push(trace_tool(name, args_val.clone(), None));
                let (out, is_err) = exec_read_tool(&req.cwd, &req.add_dirs, name, &args_val);
                trace_lines.push(trace_tool_result(&out, is_err, None));
                messages.push(json!({
                    "role": "tool",
                    "tool_call_id": id,
                    "content": out,
                }));
            }
            continue;
        }

        // No tool calls: check schema and allow 1 repair turn if invalid.
        if let Some(sv) = schema_val {
            match schema::extract_json(&content) {
                Some(parsed) => match schema::validate(sv, &parsed) {
                    Ok(()) => {
                        return Ok(LoopOk {
                            text: content,
                            structured: Some(parsed),
                            usage,
                        });
                    }
                    Err(errs) if !repaired && usage.turns < max_turns => {
                        if usage.over_budget(model, req) {
                            return Err(LoopErr::budget(usage, req.max_budget_usd.unwrap_or(0.0)));
                        }
                        repaired = true;
                        messages.push(json!({"role": "assistant", "content": content}));
                        messages.push(json!({
                            "role": "user",
                            "content": format!(
                                "Your JSON did not match the schema:\n- {}\n\nReturn ONLY a valid JSON object fixing these errors.",
                                errs.join("\n- ")
                            )
                        }));
                        continue;
                    }
                    Err(_) => {
                        return Ok(LoopOk {
                            text: content,
                            structured: None,
                            usage,
                        });
                    }
                },
                None if !repaired && usage.turns < max_turns => {
                    if usage.over_budget(model, req) {
                        return Err(LoopErr::budget(usage, req.max_budget_usd.unwrap_or(0.0)));
                    }
                    repaired = true;
                    messages.push(json!({"role": "assistant", "content": content}));
                    messages.push(json!({
                        "role": "user",
                        "content": "Return ONLY a single valid JSON object matching the schema."
                    }));
                    continue;
                }
                None => {}
            }
        }

        return Ok(LoopOk {
            text: content,
            structured: None,
            usage,
        });
    }

    Err(LoopErr::msg(
        format!("exceeded {max_turns} tool-loop turns without a final answer"),
        usage,
    ))
}

// --- Anthropic Messages API loop --------------------------------------------

#[allow(clippy::too_many_arguments)]
fn run_anthropic_loop(
    agent: &ureq::Agent,
    provider: &ApiProvider,
    api_key: Option<&str>,
    model: &str,
    system_prompt: &str,
    req: &RunRequest,
    schema_val: Option<&Value>,
    max_turns: u32,
    trace_lines: &mut Vec<String>,
) -> std::result::Result<LoopOk, LoopErr> {
    let base = provider.base_url.trim_end_matches('/');
    let url = if base.ends_with("/v1/messages") {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/messages")
    } else {
        format!("{base}/v1/messages")
    };
    let tools = anthropic_tools();
    let mut messages = vec![json!({"role": "user", "content": req.prompt})];
    let mut usage = LoopUsage::default();
    let mut repaired = false;

    for _ in 0..max_turns {
        usage.turns += 1;
        let body = json!({
            "model": model,
            "max_tokens": 8192,
            "system": system_prompt,
            "messages": messages,
            "tools": tools,
        });
        let mut call = agent
            .post(&url)
            .header("Content-Type", "application/json")
            .header("anthropic-version", "2023-06-01");
        if let Some(k) = api_key {
            call = call.header("x-api-key", k);
        }
        for (hk, hv) in &provider.headers {
            call = call.header(hk, hv);
        }
        let mut resp = call
            .send_json(&body)
            .map_err(|e| LoopErr::msg(e.to_string(), usage))?;
        let status = resp.status().as_u16();
        let text_body = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| LoopErr::msg(e.to_string(), usage))?;
        if status >= 400 {
            return Err(LoopErr::msg(format!("HTTP {status}: {text_body}"), usage));
        }
        let v: Value = serde_json::from_str(&text_body)
            .map_err(|e| LoopErr::msg(format!("invalid JSON from {url}: {e}"), usage))?;
        if let Some(u) = v.get("usage") {
            usage.input_tokens += u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
            usage.output_tokens += u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
            usage.cache_read_tokens += u
                .get("cache_read_input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            usage.cache_write_tokens += u
                .get("cache_creation_input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
        }

        let blocks = v
            .get("content")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut texts = Vec::new();
        let mut tool_results = Vec::new();
        for b in &blocks {
            match b.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(t) = b.get("text").and_then(Value::as_str) {
                        if !t.trim().is_empty() {
                            trace_lines.push(trace_text(t, None));
                        }
                        texts.push(t.to_string());
                    }
                }
                Some("tool_use") => {
                    let id = b.get("id").and_then(Value::as_str).unwrap_or("tu");
                    let name = b.get("name").and_then(Value::as_str).unwrap_or("");
                    let input = b.get("input").cloned().unwrap_or_else(|| json!({}));
                    trace_lines.push(trace_tool(name, input.clone(), None));
                    let (out, is_err) = exec_read_tool(&req.cwd, &req.add_dirs, name, &input);
                    trace_lines.push(trace_tool_result(&out, is_err, None));
                    tool_results.push(json!({
                        "type": "tool_result",
                        "tool_use_id": id,
                        "content": out,
                        "is_error": is_err,
                    }));
                }
                _ => {}
            }
        }
        if !tool_results.is_empty() {
            if usage.over_budget(model, req) {
                return Err(LoopErr::budget(usage, req.max_budget_usd.unwrap_or(0.0)));
            }
            messages.push(json!({"role": "assistant", "content": blocks}));
            messages.push(json!({"role": "user", "content": tool_results}));
            continue;
        }
        let content = texts.join("\n");
        if let Some(sv) = schema_val {
            match schema::extract_json(&content) {
                Some(parsed) => match schema::validate(sv, &parsed) {
                    Ok(()) => {
                        return Ok(LoopOk {
                            text: content,
                            structured: Some(parsed),
                            usage,
                        });
                    }
                    Err(errs) if !repaired && usage.turns < max_turns => {
                        if usage.over_budget(model, req) {
                            return Err(LoopErr::budget(usage, req.max_budget_usd.unwrap_or(0.0)));
                        }
                        repaired = true;
                        messages.push(json!({"role": "assistant", "content": content}));
                        messages.push(json!({
                            "role": "user",
                            "content": format!(
                                "Your JSON did not match the schema:\n- {}\n\nReturn ONLY a valid JSON object fixing these errors.",
                                errs.join("\n- ")
                            )
                        }));
                        continue;
                    }
                    Err(_) => {
                        return Ok(LoopOk {
                            text: content,
                            structured: None,
                            usage,
                        });
                    }
                },
                None if !repaired && usage.turns < max_turns => {
                    if usage.over_budget(model, req) {
                        return Err(LoopErr::budget(usage, req.max_budget_usd.unwrap_or(0.0)));
                    }
                    repaired = true;
                    messages.push(json!({"role": "assistant", "content": content}));
                    messages.push(json!({
                        "role": "user",
                        "content": "Return ONLY a single valid JSON object matching the schema."
                    }));
                    continue;
                }
                None => {}
            }
        }
        return Ok(LoopOk {
            text: content,
            structured: None,
            usage,
        });
    }
    Err(LoopErr::msg(
        format!("exceeded {max_turns} tool-loop turns without a final answer"),
        usage,
    ))
}

// --- Google Gemini API loop -------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn run_gemini_loop(
    agent: &ureq::Agent,
    provider: &ApiProvider,
    api_key: Option<&str>,
    model: &str,
    system_prompt: &str,
    req: &RunRequest,
    schema_val: Option<&Value>,
    max_turns: u32,
    trace_lines: &mut Vec<String>,
) -> std::result::Result<LoopOk, LoopErr> {
    let base = provider.base_url.trim_end_matches('/');
    // Never place the API key in the URL query string: send it via
    // `x-goog-api-key` so transport/parse errors cannot leak secrets.
    let url = format!("{base}/v1beta/models/{model}:generateContent");
    let tools = gemini_tools();
    let mut contents = vec![json!({
        "role": "user",
        "parts": [{"text": req.prompt}]
    })];
    let mut usage = LoopUsage::default();
    let mut repaired = false;

    for _ in 0..max_turns {
        usage.turns += 1;
        let mut body = json!({
            "systemInstruction": {"parts": [{"text": system_prompt}]},
            "contents": contents,
            "tools": [{"functionDeclarations": tools}],
        });
        if schema_val.is_some() {
            body["generationConfig"] = json!({"responseMimeType": "application/json"});
        }
        let mut call = agent.post(&url).header("Content-Type", "application/json");
        if let Some(k) = api_key {
            call = call.header("x-goog-api-key", k);
        }
        for (hk, hv) in &provider.headers {
            call = call.header(hk, hv);
        }
        let mut resp = call
            .send_json(&body)
            .map_err(|e| LoopErr::msg(e.to_string(), usage))?;
        let status = resp.status().as_u16();
        let text_body = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| LoopErr::msg(e.to_string(), usage))?;
        if status >= 400 {
            return Err(LoopErr::msg(format!("HTTP {status}: {text_body}"), usage));
        }
        let v: Value = serde_json::from_str(&text_body)
            .map_err(|e| LoopErr::msg(format!("invalid JSON from {url}: {e}"), usage))?;
        if let Some(u) = v.get("usageMetadata") {
            let prompt_t = u
                .get("promptTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let cached_t = u
                .get("cachedContentTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            usage.input_tokens += prompt_t.saturating_sub(cached_t);
            usage.output_tokens += u
                .get("candidatesTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                + u.get("thoughtsTokenCount")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
            usage.cache_read_tokens += cached_t;
        }
        let parts = v
            .pointer("/candidates/0/content/parts")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut texts = Vec::new();
        let mut fn_responses = Vec::new();
        for p in &parts {
            if let Some(t) = p.get("text").and_then(Value::as_str) {
                if !t.trim().is_empty() {
                    trace_lines.push(trace_text(t, None));
                }
                texts.push(t.to_string());
            }
            if let Some(fc) = p.get("functionCall") {
                let name = fc.get("name").and_then(Value::as_str).unwrap_or("");
                let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                trace_lines.push(trace_tool(name, args.clone(), None));
                let (out, is_err) = exec_read_tool(&req.cwd, &req.add_dirs, name, &args);
                trace_lines.push(trace_tool_result(&out, is_err, None));
                fn_responses.push(json!({
                    "functionResponse": {
                        "name": name,
                        "response": {"output": out, "is_error": is_err}
                    }
                }));
            }
        }
        if !fn_responses.is_empty() {
            if usage.over_budget(model, req) {
                return Err(LoopErr::budget(usage, req.max_budget_usd.unwrap_or(0.0)));
            }
            contents.push(json!({"role": "model", "parts": parts}));
            contents.push(json!({"role": "user", "parts": fn_responses}));
            continue;
        }
        let content = texts.join("\n");
        if let Some(sv) = schema_val {
            match schema::extract_json(&content) {
                Some(parsed) => match schema::validate(sv, &parsed) {
                    Ok(()) => {
                        return Ok(LoopOk {
                            text: content,
                            structured: Some(parsed),
                            usage,
                        });
                    }
                    Err(errs) if !repaired && usage.turns < max_turns => {
                        if usage.over_budget(model, req) {
                            return Err(LoopErr::budget(usage, req.max_budget_usd.unwrap_or(0.0)));
                        }
                        repaired = true;
                        contents.push(json!({"role": "model", "parts": [{"text": content}]}));
                        contents.push(json!({
                            "role": "user",
                            "parts": [{"text": format!(
                                "Your JSON did not match the schema:\n- {}\n\nReturn ONLY a valid JSON object fixing these errors.",
                                errs.join("\n- ")
                            )}]
                        }));
                        continue;
                    }
                    Err(_) => {
                        return Ok(LoopOk {
                            text: content,
                            structured: None,
                            usage,
                        });
                    }
                },
                None if !repaired && usage.turns < max_turns => {
                    if usage.over_budget(model, req) {
                        return Err(LoopErr::budget(usage, req.max_budget_usd.unwrap_or(0.0)));
                    }
                    repaired = true;
                    contents.push(json!({"role": "model", "parts": [{"text": content}]}));
                    contents.push(json!({
                        "role": "user",
                        "parts": [{"text": "Return ONLY a single valid JSON object matching the schema."}]
                    }));
                    continue;
                }
                None => {}
            }
        }
        return Ok(LoopOk {
            text: content,
            structured: None,
            usage,
        });
    }
    Err(LoopErr::msg(
        format!("exceeded {max_turns} tool-loop turns without a final answer"),
        usage,
    ))
}

// --- Confined Read-Only Tools -----------------------------------------------

fn tool_specs() -> Vec<(&'static str, &'static str, Value)> {
    vec![
        (
            "read_file",
            "Read a UTF-8 file inside the repository (optional 1-based start_line and end_line).",
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Path relative to the workspace root"},
                    "start_line": {"type": "integer", "minimum": 1},
                    "end_line": {"type": "integer", "minimum": 1}
                },
                "required": ["path"]
            }),
        ),
        (
            "list_files",
            "List files inside a repository directory (up to 200 entries).",
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Optional subdirectory relative to workspace root"}
                }
            }),
        ),
        (
            "search_files",
            "Search for a plain-text substring across files in the repository.",
            json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "Case-sensitive substring to find"},
                    "path": {"type": "string", "description": "Optional subdirectory"}
                },
                "required": ["query"]
            }),
        ),
        (
            "git_read",
            "Run a read-only git command (diff, status, log, show, rev-parse, merge-base, ls-files, blame).",
            json!({
                "type": "object",
                "properties": {
                    "args": {
                        "type": "array",
                        "items": {"type": "string"},
                        "description": "Git arguments starting with a read-only subcommand"
                    }
                },
                "required": ["args"]
            }),
        ),
    ]
}

fn openai_tools() -> Value {
    Value::Array(
        tool_specs()
            .into_iter()
            .map(|(name, desc, params)| {
                json!({
                    "type": "function",
                    "function": {
                        "name": name,
                        "description": desc,
                        "parameters": params
                    }
                })
            })
            .collect(),
    )
}

fn anthropic_tools() -> Value {
    Value::Array(
        tool_specs()
            .into_iter()
            .map(|(name, desc, params)| {
                json!({
                    "name": name,
                    "description": desc,
                    "input_schema": params
                })
            })
            .collect(),
    )
}

fn gemini_tools() -> Value {
    Value::Array(
        tool_specs()
            .into_iter()
            .map(|(name, desc, params)| {
                json!({
                    "name": name,
                    "description": desc,
                    "parameters": params
                })
            })
            .collect(),
    )
}

/// Resolves `rel` strictly inside `cwd` or one of `allowed_dirs`.
fn confine_path(
    cwd: &Path,
    allowed_dirs: &[PathBuf],
    rel: &str,
) -> std::result::Result<PathBuf, String> {
    let base = dunce::canonicalize(cwd).map_err(|e| format!("workspace error: {e}"))?;
    let candidate = if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        base.join(rel)
    };
    let resolved = dunce::canonicalize(&candidate).map_err(|e| format!("{rel}: {e}"))?;
    if resolved.starts_with(&base) {
        return Ok(resolved);
    }
    for d in allowed_dirs {
        if let Ok(canon) = dunce::canonicalize(d)
            && resolved.starts_with(&canon)
        {
            return Ok(resolved);
        }
    }
    Err(format!("{rel}: path is outside the allowed workspace"))
}

fn exec_read_tool(
    cwd: &Path,
    allowed_dirs: &[PathBuf],
    name: &str,
    args: &Value,
) -> (String, bool) {
    let res = match name {
        "read_file" => tool_read_file(cwd, allowed_dirs, args),
        "list_files" => tool_list_files(cwd, allowed_dirs, args),
        "search_files" => tool_search_files(cwd, allowed_dirs, args),
        "git_read" => tool_git_read(cwd, args),
        other => Err(format!("unknown tool `{other}`")),
    };
    match res {
        Ok(s) => (truncate_output(s), false),
        Err(e) => (e, true),
    }
}

fn tool_read_file(
    cwd: &Path,
    allowed_dirs: &[PathBuf],
    args: &Value,
) -> std::result::Result<String, String> {
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing `path`".to_string())?;
    let resolved = confine_path(cwd, allowed_dirs, path)?;
    let content = fs::read_to_string(&resolved).map_err(|e| format!("{path}: {e}"))?;
    let start = args
        .get("start_line")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(1) as usize;
    let end = args
        .get("end_line")
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    let lines: Vec<String> = content
        .lines()
        .enumerate()
        .skip(start - 1)
        .take_while(|(i, _)| end.is_none_or(|e| *i < e))
        .map(|(i, l)| format!("{}: {l}", i + 1))
        .collect();
    Ok(lines.join("\n"))
}

fn tool_list_files(
    cwd: &Path,
    allowed_dirs: &[PathBuf],
    args: &Value,
) -> std::result::Result<String, String> {
    let rel = args.get("path").and_then(Value::as_str).unwrap_or(".");
    let root = confine_path(cwd, allowed_dirs, rel)?;
    let mut out = Vec::new();
    walk_files(&root, &root, &mut out, 200);
    Ok(out.join("\n"))
}

fn walk_files(base: &Path, dir: &Path, out: &mut Vec<String>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if out.len() >= limit {
            return;
        }
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if matches!(name, ".git" | "target" | "node_modules") {
            continue;
        }
        // Never follow symlinks: prevents escaping the workspace and symlink cycles.
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            walk_files(base, &p, out, limit);
        } else if meta.is_file()
            && let Ok(rel) = p.strip_prefix(base)
        {
            out.push(crate::paths::display(rel));
        }
    }
}

fn tool_search_files(
    cwd: &Path,
    allowed_dirs: &[PathBuf],
    args: &Value,
) -> std::result::Result<String, String> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .filter(|q| !q.is_empty())
        .ok_or_else(|| "missing `query`".to_string())?;
    let rel = args.get("path").and_then(Value::as_str).unwrap_or(".");
    let root = confine_path(cwd, allowed_dirs, rel)?;
    let mut files = Vec::new();
    walk_files(&root, &root, &mut files, 500);
    let mut hits = Vec::new();
    for f in files {
        if hits.len() >= 100 {
            break;
        }
        let full = root.join(&f);
        let Ok(confined) = confine_path(cwd, allowed_dirs, &crate::paths::display(&full)) else {
            continue;
        };
        let Ok(meta) = fs::metadata(&confined) else {
            continue;
        };
        if meta.len() > 512_000 {
            continue;
        }
        let Ok(body) = fs::read_to_string(&confined) else {
            continue;
        };
        for (i, line) in body.lines().enumerate() {
            if line.contains(query) {
                hits.push(format!("{f}:{}: {}", i + 1, line.trim()));
                if hits.len() >= 100 {
                    break;
                }
            }
        }
    }
    Ok(if hits.is_empty() {
        "no matches".into()
    } else {
        hits.join("\n")
    })
}

/// Strict per-subcommand flag allowlist for `git_read`.
///
/// Using an allowlist instead of a blocklist eliminates Git's `parse-options`
/// unambiguous-prefix bypasses (e.g. `git blame --con=/etc/hosts`, `git show --out=...`,
/// `git diff --no-in ...`). Any flag not explicitly permitted here is rejected.
fn validate_git_read_args(sub: &str, rest: &[String]) -> std::result::Result<(), String> {
    let mut i = 0;
    while i < rest.len() {
        let a = rest[i].as_str();
        if a == "--" {
            // Everything after `--` is strictly a pathspec; Git stops parsing options.
            return Ok(());
        }
        if !a.starts_with('-') {
            i += 1;
            continue;
        }
        let is_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        let allowed = match sub {
            "diff" => {
                if matches!(
                    a,
                    "--stat"
                        | "--numstat"
                        | "--shortstat"
                        | "--name-only"
                        | "--name-status"
                        | "--summary"
                        | "--no-color"
                        | "--no-renames"
                        | "--cached"
                        | "--staged"
                        | "--word-diff"
                        | "--ignore-space-change"
                        | "-b"
                        | "--ignore-all-space"
                        | "-w"
                        | "--ignore-blank-lines"
                        | "--pickaxe-all"
                        | "--no-ext-diff"
                        | "--no-textconv"
                ) || a.strip_prefix("-U").is_some_and(is_digits)
                    || a.strip_prefix("--unified=").is_some_and(is_digits)
                    || (a.starts_with("-S") && a.len() > 2)
                    || (a.starts_with("-G") && a.len() > 2)
                {
                    true
                } else if matches!(a, "-U" | "-S" | "-G") {
                    let Some(next) = rest.get(i + 1) else {
                        return Err(format!("git flag `{a}` requires a value"));
                    };
                    if a == "-U" && !is_digits(next) {
                        return Err(format!(
                            "git flag `-U` requires a numeric value, got `{next}`"
                        ));
                    }
                    i += 1;
                    true
                } else {
                    false
                }
            }
            "show" => {
                matches!(
                    a,
                    "--stat"
                        | "--numstat"
                        | "--shortstat"
                        | "--name-only"
                        | "--name-status"
                        | "--no-patch"
                        | "-s"
                        | "--no-color"
                        | "--oneline"
                        | "--no-ext-diff"
                        | "--no-textconv"
                ) || a.starts_with("--format=")
                    || a.starts_with("--pretty=")
                    || a.strip_prefix("-U").is_some_and(is_digits)
                    || a.strip_prefix("--unified=").is_some_and(is_digits)
            }
            "log" => {
                if matches!(
                    a,
                    "--oneline"
                        | "--stat"
                        | "--numstat"
                        | "--name-only"
                        | "--name-status"
                        | "--no-color"
                        | "--graph"
                        | "--decorate"
                        | "--no-merges"
                        | "--merges"
                        | "--first-parent"
                        | "-p"
                        | "--patch"
                        | "--follow"
                        | "--reverse"
                        | "--no-ext-diff"
                        | "--no-textconv"
                ) || a.strip_prefix('-').is_some_and(is_digits)
                    || a.strip_prefix("-n").is_some_and(is_digits)
                    || a.strip_prefix("--max-count=").is_some_and(is_digits)
                    || a.starts_with("--format=")
                    || a.starts_with("--pretty=")
                    || a.starts_with("--since=")
                    || a.starts_with("--after=")
                    || a.starts_with("--until=")
                    || a.starts_with("--before=")
                    || a.starts_with("--author=")
                    || a.starts_with("--grep=")
                {
                    true
                } else if a == "-n" {
                    let Some(next) = rest.get(i + 1) else {
                        return Err("git flag `-n` requires a count".into());
                    };
                    if !is_digits(next) {
                        return Err(format!(
                            "git flag `-n` requires a numeric count, got `{next}`"
                        ));
                    }
                    i += 1;
                    true
                } else {
                    false
                }
            }
            "status" => matches!(
                a,
                "--short"
                    | "-s"
                    | "--porcelain"
                    | "--porcelain=v1"
                    | "--porcelain=v2"
                    | "--branch"
                    | "-b"
                    | "--untracked-files"
                    | "--untracked-files=no"
                    | "--untracked-files=normal"
                    | "--untracked-files=all"
                    | "-u"
                    | "-uno"
                    | "-unormal"
                    | "-uall"
            ),
            "blame" => {
                if matches!(
                    a,
                    "-n" | "--show-number"
                        | "-e"
                        | "--show-email"
                        | "-s"
                        | "-w"
                        | "--porcelain"
                        | "--line-porcelain"
                ) || (a.starts_with("-L") && a.len() > 2)
                    || a.strip_prefix("--date=").is_some_and(|v| {
                        !v.is_empty()
                            && v.bytes()
                                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b':'))
                    })
                {
                    true
                } else if a == "-L" {
                    let Some(next) = rest.get(i + 1) else {
                        return Err("git flag `-L` requires a line range".into());
                    };
                    if next.starts_with('-') {
                        return Err(format!("git flag `-L` requires a line range, got `{next}`"));
                    }
                    i += 1;
                    true
                } else {
                    false
                }
            }
            _ => false,
        };
        if !allowed {
            return Err(format!(
                "git flag `{a}` is not allowed in confined read-only git_read `{sub}`"
            ));
        }
        i += 1;
    }
    Ok(())
}

fn tool_git_read(cwd: &Path, args: &Value) -> std::result::Result<String, String> {
    let list: Vec<String> = args
        .get("args")
        .and_then(Value::as_array)
        .ok_or_else(|| "missing `args` array".to_string())?
        .iter()
        .filter_map(|v| v.as_str().map(String::from))
        .collect();
    let Some(sub) = list.first() else {
        return Err("empty git args".into());
    };
    if !ALLOWED_GIT_READ.contains(&sub.as_str()) {
        return Err(format!(
            "git subcommand `{sub}` is not allowed; permitted read-only subcommands: {}",
            ALLOWED_GIT_READ.join(", ")
        ));
    }
    validate_git_read_args(sub, &list[1..])?;
    let mut full_args = vec!["--no-pager".to_string(), sub.clone()];
    if matches!(sub.as_str(), "diff" | "show" | "log") {
        full_args.push("--no-ext-diff".into());
        full_args.push("--no-textconv".into());
    }
    full_args.extend(list.into_iter().skip(1));
    let out = crate::process::command("git")
        .args(&full_args)
        .current_dir(cwd)
        .output()
        .map_err(|e| format!("git failed: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn truncate_output(s: String) -> String {
    if s.len() <= MAX_TOOL_OUTPUT_CHARS {
        s
    } else {
        let mut end = MAX_TOOL_OUTPUT_CHARS;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}\n… (truncated)", &s[..end])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn mock_server(replies: Vec<Value>) -> (String, std::thread::JoinHandle<()>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = server.server_addr().to_ip().unwrap();
        let base_url = format!("http://{addr}");
        let handle = std::thread::spawn(move || {
            for reply in replies {
                let mut req = server.recv().unwrap();
                let mut body = String::new();
                let _ = req.as_reader().read_to_string(&mut body);
                let resp = tiny_http::Response::from_string(reply.to_string()).with_header(
                    tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap(),
                );
                let _ = req.respond(resp);
            }
        });
        (base_url, handle)
    }

    #[test]
    fn openai_compatible_tool_loop_and_schema_repair_work_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("hello.txt"), "line1\nsecret-val\n").unwrap();

        let (base_url, handle) = mock_server(vec![
            // Turn 1: model calls read_file tool
            json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": null,
                        "tool_calls": [{
                            "id": "call_1",
                            "type": "function",
                            "function": {
                                "name": "read_file",
                                "arguments": "{\"path\":\"hello.txt\"}"
                            }
                        }]
                    }
                }],
                "usage": {"prompt_tokens": 100, "completion_tokens": 20}
            }),
            // Turn 2: model returns invalid JSON missing required field -> triggers repair turn
            json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "{\"wrong\": true}"
                    }
                }],
                "usage": {"prompt_tokens": 150, "completion_tokens": 15}
            }),
            // Turn 3: model repairs JSON to match schema
            json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "{\"verdict\": \"approve\"}"
                    }
                }],
                "usage": {"prompt_tokens": 200, "completion_tokens": 10}
            }),
        ]);

        let mut providers = BTreeMap::new();
        providers.insert(
            "localmock".into(),
            ApiProvider {
                kind: ApiKind::OpenaiCompatible,
                base_url,
                api_key_env: None,
                default_model: Some("gpt-5".into()),
                headers: BTreeMap::new(),
                max_turns: Some(6),
            },
        );
        let req = RunRequest {
            role: "reviewer".into(),
            room: "assay".into(),
            engine: Some("localmock".into()),
            model: Some("gpt-5".into()),
            read_only: true,
            prompt: "Review hello.txt".into(),
            json_schema: Some(
                r#"{"type":"object","required":["verdict"],"properties":{"verdict":{"type":"string"}}}"#
                    .into(),
            ),
            cwd: dir.path().to_path_buf(),
            providers,
            ..Default::default()
        };

        let outcome = run(&req, "localmock");
        handle.join().unwrap();
        assert!(outcome.failure.is_none(), "{:?}", outcome.failure);
        assert_eq!(outcome.structured().unwrap()["verdict"], "approve");
        let u = outcome.result.as_ref().unwrap().usage("assay", "reviewer");
        assert_eq!(u[0].input_tokens, 450);
        assert_eq!(u[0].output_tokens, 45);
        assert!(u[0].cost_usd > 0.0);
    }

    #[test]
    fn anthropic_and_gemini_api_protocols_work() {
        let dir = tempfile::tempdir().unwrap();
        // Anthropic mock
        let (a_url, a_h) = mock_server(vec![json!({
            "content": [{"type": "text", "text": "{\"ok\": true}"}],
            "usage": {"input_tokens": 50, "output_tokens": 10, "cache_read_input_tokens": 5}
        })]);
        let mut providers = BTreeMap::new();
        providers.insert(
            "amock".into(),
            ApiProvider {
                kind: ApiKind::Anthropic,
                base_url: a_url,
                api_key_env: None,
                default_model: Some("claude-sonnet-5".into()),
                headers: BTreeMap::new(),
                max_turns: Some(4),
            },
        );
        let req = RunRequest {
            role: "reviewer".into(),
            room: "assay".into(),
            read_only: true,
            prompt: "test".into(),
            json_schema: Some(r#"{"type":"object","required":["ok"]}"#.into()),
            cwd: dir.path().to_path_buf(),
            providers,
            ..Default::default()
        };
        let o = run(&req, "amock");
        a_h.join().unwrap();
        assert!(o.failure.is_none(), "{:?}", o.failure);
        assert_eq!(o.structured().unwrap()["ok"], true);

        // Gemini mock
        let (g_url, g_h) = mock_server(vec![json!({
            "candidates": [{"content": {"parts": [{"text": "{\"ok\": true}"}]}}],
            "usageMetadata": {"promptTokenCount": 60, "candidatesTokenCount": 12, "thoughtsTokenCount": 8}
        })]);
        let mut g_providers = BTreeMap::new();
        g_providers.insert(
            "gmock".into(),
            ApiProvider {
                kind: ApiKind::Gemini,
                base_url: g_url,
                api_key_env: None,
                default_model: Some("gemini-2.5-pro".into()),
                headers: BTreeMap::new(),
                max_turns: Some(4),
            },
        );
        let req2 = RunRequest {
            role: "reviewer".into(),
            room: "assay".into(),
            read_only: true,
            prompt: "test".into(),
            json_schema: Some(r#"{"type":"object","required":["ok"]}"#.into()),
            cwd: dir.path().to_path_buf(),
            providers: g_providers,
            ..Default::default()
        };
        let o2 = run(&req2, "gmock");
        g_h.join().unwrap();
        assert!(o2.failure.is_none(), "{:?}", o2.failure);
        assert_eq!(o2.structured().unwrap()["ok"], true);
    }

    #[test]
    fn api_engine_refuses_write_roles_unless_sandbox_off() {
        let req = RunRequest {
            role: "fixer".into(),
            read_only: false,
            sandbox_off: false,
            ..Default::default()
        };
        let o = run(&req, "openai");
        assert!(matches!(o.failure, Some(Failure::Error { .. })));
    }

    #[test]
    fn confine_path_blocks_traversal_outside_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret.txt"), "nope").unwrap();
        let res = confine_path(
            dir.path(),
            &[],
            outside.path().join("secret.txt").to_str().unwrap(),
        );
        assert!(res.is_err());
    }

    #[test]
    fn gemini_sends_key_in_header_and_never_leaks_secret_in_errors() {
        let dir = tempfile::tempdir().unwrap();
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = server.server_addr().to_ip().unwrap();
        let base_url = format!("http://{addr}");
        let handle = std::thread::spawn(move || {
            let req = server.recv().unwrap();
            let url = req.url().to_string();
            let key_hdr = req
                .headers()
                .iter()
                .find(|h| {
                    h.field
                        .as_str()
                        .as_str()
                        .eq_ignore_ascii_case("x-goog-api-key")
                })
                .map(|h| h.value.as_str().to_string());
            let _ = req.respond(tiny_http::Response::from_string("not-valid-json"));
            (url, key_hdr)
        });

        let secret = "AIzaSySecretKeyNeverLeak12345";
        let mut providers = BTreeMap::new();
        providers.insert(
            "gsec".into(),
            ApiProvider {
                kind: ApiKind::Gemini,
                base_url,
                api_key_env: Some("HALL_TEST_GEMINI_SECRET".into()),
                default_model: Some("gemini-2.5-pro".into()),
                headers: BTreeMap::new(),
                max_turns: Some(2),
            },
        );
        // SAFETY: unique env var used only by this test.
        unsafe {
            std::env::set_var("HALL_TEST_GEMINI_SECRET", secret);
        }
        let req = RunRequest {
            role: "reviewer".into(),
            room: "assay".into(),
            read_only: true,
            prompt: "hi".into(),
            cwd: dir.path().to_path_buf(),
            providers,
            ..Default::default()
        };
        let o = run(&req, "gsec");
        unsafe {
            std::env::remove_var("HALL_TEST_GEMINI_SECRET");
        }
        let (seen_url, seen_hdr) = handle.join().unwrap();
        assert!(!seen_url.contains(secret), "secret in URL: {seen_url}");
        assert_eq!(seen_hdr.as_deref(), Some(secret));
        assert!(o.failure.is_some());
        assert!(!o.raw.contains(secret), "secret in raw: {}", o.raw);
        assert!(!o.stderr.contains(secret), "secret in stderr: {}", o.stderr);
    }

    #[test]
    fn tool_git_read_rejects_dangerous_flags_and_allows_safe_subcommands() {
        let dir = tempfile::tempdir().unwrap();
        for bad in [
            json!({"args": ["commit", "-m", "x"]}),
            json!({"args": ["show", "--output=/tmp/evil", "HEAD:a"]}),
            json!({"args": ["show", "--out=/tmp/evil", "HEAD:a"]}),
            json!({"args": ["blame", "--contents=/etc/passwd", "a"]}),
            json!({"args": ["blame", "--con=/etc/passwd", "a"]}),
            json!({"args": ["blame", "--con", "/etc/passwd", "a"]}),
            json!({"args": ["diff", "--no-index", "/etc/passwd", "/dev/null"]}),
            json!({"args": ["diff", "--no-in", "/etc/passwd", "/dev/null"]}),
            json!({"args": ["diff", "--ext-diff"]}),
            json!({"args": ["diff", "--ext-d"]}),
            json!({"args": ["show", "--textconv", "HEAD"]}),
            json!({"args": ["show", "--textc", "HEAD"]}),
            json!({"args": ["log", "--paginate"]}),
            json!({"args": ["log", "-C", "/tmp"]}),
            json!({"args": ["log", "-n", "--exec-path"]}),
        ] {
            let (_, is_err) = exec_read_tool(dir.path(), &[], "git_read", &bad);
            assert!(is_err, "expected rejection for {bad}");
        }
        let _ = crate::process::command("git")
            .args(["init", "-q"])
            .current_dir(dir.path())
            .output();
        fs::write(dir.path().join("a.txt"), "hello\n").unwrap();
        let _ = crate::process::command("git")
            .args(["add", "a.txt"])
            .current_dir(dir.path())
            .output();
        let _ = crate::process::command("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@e",
                "commit",
                "-q",
                "-m",
                "init",
            ])
            .current_dir(dir.path())
            .output();
        for ok in [
            json!({"args": ["status", "--short"]}),
            json!({"args": ["diff", "--stat"]}),
            json!({"args": ["log", "-n", "5", "--oneline"]}),
            json!({"args": ["show", "--stat", "HEAD"]}),
            json!({"args": ["blame", "-L", "1,1", "--", "a.txt"]}),
        ] {
            let (out, is_err) = exec_read_tool(dir.path(), &[], "git_read", &ok);
            assert!(!is_err, "expected {ok} to succeed, got error: {out}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn walk_and_search_skip_symlinks_outside_workspace_and_cycles() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("keys.json"), "SECRET_TOKEN_XYZ\n").unwrap();
        fs::write(dir.path().join("safe.txt"), "hello world\n").unwrap();
        symlink(
            outside.path().join("keys.json"),
            dir.path().join("leak.json"),
        )
        .unwrap();
        symlink(outside.path(), dir.path().join("ext_dir")).unwrap();
        symlink(dir.path(), dir.path().join("self_loop")).unwrap();

        let (listed, is_err) = exec_read_tool(dir.path(), &[], "list_files", &json!({}));
        assert!(!is_err);
        assert!(listed.contains("safe.txt"), "{listed}");
        assert!(!listed.contains("leak.json"), "{listed}");
        assert!(!listed.contains("ext_dir"), "{listed}");

        let (searched, is_err) = exec_read_tool(
            dir.path(),
            &[],
            "search_files",
            &json!({"query": "SECRET_TOKEN_XYZ"}),
        );
        assert!(!is_err);
        assert_eq!(searched, "no matches");
    }

    #[test]
    fn cached_tokens_are_not_double_counted_and_budget_and_errors_keep_usage() {
        let dir = tempfile::tempdir().unwrap();
        let (base_url, handle) = mock_server(vec![json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{
                        "id": "c1",
                        "type": "function",
                        "function": {"name": "list_files", "arguments": "{}"}
                    }]
                }
            }],
            "usage": {
                "prompt_tokens": 1000,
                "completion_tokens": 100,
                "prompt_tokens_details": {"cached_tokens": 800}
            }
        })]);
        let mut providers = BTreeMap::new();
        providers.insert(
            "bmock".into(),
            ApiProvider {
                kind: ApiKind::OpenaiCompatible,
                base_url,
                api_key_env: None,
                default_model: Some("gpt-5".into()),
                headers: BTreeMap::new(),
                max_turns: Some(4),
            },
        );
        let req = RunRequest {
            role: "reviewer".into(),
            room: "assay".into(),
            read_only: true,
            prompt: "review".into(),
            max_budget_usd: Some(0.0001),
            cwd: dir.path().to_path_buf(),
            providers,
            ..Default::default()
        };
        let o = run(&req, "bmock");
        handle.join().unwrap();
        assert_eq!(o.failure, Some(Failure::Budget));
        let u = o.result.as_ref().unwrap().usage("assay", "reviewer");
        assert_eq!(u[0].input_tokens, 200, "cached tokens subtracted");
        assert_eq!(u[0].cache_read_tokens, 800);
        assert_eq!(u[0].output_tokens, 100);
    }

    #[test]
    fn engine_api_strips_first_party_provider_prefix_and_classifies_errors() {
        assert!(matches!(
            classify_api_error("HTTP 429: too many requests", "gpt-5"),
            Failure::RateLimited { .. }
        ));
        assert!(matches!(
            classify_api_error("HTTP 404: model_not_found for model foo", "foo"),
            Failure::ModelUnavailable { .. }
        ));

        let dir = tempfile::tempdir().unwrap();
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = server.server_addr().to_ip().unwrap();
        let base_url = format!("http://{addr}");
        let handle = std::thread::spawn(move || {
            let mut req = server.recv().unwrap();
            let mut body = String::new();
            let _ = req.as_reader().read_to_string(&mut body);
            let parsed: Value = serde_json::from_str(&body).unwrap();
            let resp = tiny_http::Response::from_string(
                json!({
                    "choices": [{"message": {"role": "assistant", "content": "ok"}}],
                    "usage": {"prompt_tokens": 10, "completion_tokens": 5}
                })
                .to_string(),
            );
            let _ = req.respond(resp);
            parsed["model"].as_str().unwrap().to_string()
        });
        let mut providers = BTreeMap::new();
        providers.insert(
            "openai".into(),
            ApiProvider {
                kind: ApiKind::OpenaiCompatible,
                base_url,
                api_key_env: None,
                default_model: Some("gpt-5".into()),
                headers: BTreeMap::new(),
                max_turns: Some(2),
            },
        );
        let req = RunRequest {
            role: "reviewer".into(),
            room: "assay".into(),
            engine: Some("api".into()),
            model: Some("openai/gpt-5-mini".into()),
            read_only: true,
            prompt: "hi".into(),
            cwd: dir.path().to_path_buf(),
            providers,
            ..Default::default()
        };
        let o = run(&req, "api");
        let sent_model = handle.join().unwrap();
        assert!(o.failure.is_none(), "{:?}", o.failure);
        assert_eq!(sent_model, "gpt-5-mini");
    }
}

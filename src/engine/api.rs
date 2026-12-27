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

    // Resolve the API provider configuration.
    let provider_key = if engine_name.eq_ignore_ascii_case("api") {
        // When engine = "api", inspect model prefix or default to openai.
        req.model
            .as_deref()
            .and_then(|m| m.split_once('/'))
            .map(|(p, _)| p)
            .unwrap_or("openai")
            .to_string()
    } else {
        engine_name.to_string()
    };

    let mut config_stub = crate::config::Config::default();
    config_stub.engines.providers = req.providers.clone();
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

    let model = req
        .model
        .clone()
        .filter(|m| !m.trim().is_empty())
        .or_else(|| provider.default_model.clone())
        .unwrap_or_else(|| "gpt-5".into());

    let api_key = keys::resolve(&provider_key, &provider).map(|(k, _)| k);
    let needs_key = provider.api_key_env.is_some()
        && !provider.base_url.starts_with("http://127.0.0.1")
        && !provider.base_url.starts_with("http://localhost");
    if needs_key && api_key.is_none() {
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
                ok.input_tokens,
                ok.output_tokens,
                ok.cache_read_tokens,
                ok.cache_write_tokens,
                None,
                Some(ok.turns),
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
            }
        }
        Err(api_err) => {
            let failure = classify_api_error(&api_err, &model);
            let pr = build_print_result(
                &model,
                None,
                Some(api_err.clone()),
                None,
                0,
                0,
                0,
                0,
                None,
                Some(1),
                duration_ms,
                true,
                "error",
                &req.prices,
            );
            trace_lines.push(trace_result(&pr));
            RunOutcome {
                result: Some(pr),
                raw: format!("{}\n", trace_lines.join("\n")),
                stderr: api_err,
                exit_code: Some(1),
                duration_ms,
                failure: Some(failure),
            }
        }
    };
    write_stream_file(req, &outcome);
    outcome
}

struct LoopOk {
    text: String,
    structured: Option<Value>,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    turns: u32,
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
) -> std::result::Result<LoopOk, String> {
    let url = format!(
        "{}/chat/completions",
        provider.base_url.trim_end_matches('/')
    );
    let tools = openai_tools();
    let mut messages = vec![
        json!({"role": "system", "content": system_prompt}),
        json!({"role": "user", "content": req.prompt}),
    ];
    let mut input_tokens = 0u64;
    let mut output_tokens = 0u64;
    let mut cache_read_tokens = 0u64;
    let mut turns = 0u32;
    let mut repaired = false;

    for _ in 0..max_turns {
        turns += 1;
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
        let mut resp = call.send_json(&body).map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let text_body = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        if status >= 400 {
            return Err(format!("HTTP {status}: {text_body}"));
        }
        let v: Value = serde_json::from_str(&text_body)
            .map_err(|e| format!("invalid JSON from {url}: {e}"))?;
        if let Some(u) = v.get("usage") {
            input_tokens += u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0);
            output_tokens += u
                .get("completion_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            cache_read_tokens += u
                .pointer("/prompt_tokens_details/cached_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
        }
        let msg = v
            .pointer("/choices/0/message")
            .ok_or_else(|| "API response missing choices[0].message".to_string())?;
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
                            input_tokens,
                            output_tokens,
                            cache_read_tokens,
                            cache_write_tokens: 0,
                            turns,
                        });
                    }
                    Err(errs) if !repaired && turns < max_turns => {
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
                            input_tokens,
                            output_tokens,
                            cache_read_tokens,
                            cache_write_tokens: 0,
                            turns,
                        });
                    }
                },
                None if !repaired && turns < max_turns => {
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
            input_tokens,
            output_tokens,
            cache_read_tokens,
            cache_write_tokens: 0,
            turns,
        });
    }

    Err(format!(
        "exceeded {max_turns} tool-loop turns without a final answer"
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
) -> std::result::Result<LoopOk, String> {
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
    let mut input_tokens = 0u64;
    let mut output_tokens = 0u64;
    let mut cache_read_tokens = 0u64;
    let mut cache_write_tokens = 0u64;
    let mut turns = 0u32;
    let mut repaired = false;

    for _ in 0..max_turns {
        turns += 1;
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
        let mut resp = call.send_json(&body).map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let text_body = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        if status >= 400 {
            return Err(format!("HTTP {status}: {text_body}"));
        }
        let v: Value = serde_json::from_str(&text_body)
            .map_err(|e| format!("invalid JSON from {url}: {e}"))?;
        if let Some(u) = v.get("usage") {
            input_tokens += u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
            output_tokens += u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
            cache_read_tokens += u
                .get("cache_read_input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            cache_write_tokens += u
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
                            input_tokens,
                            output_tokens,
                            cache_read_tokens,
                            cache_write_tokens,
                            turns,
                        });
                    }
                    Err(errs) if !repaired && turns < max_turns => {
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
                            input_tokens,
                            output_tokens,
                            cache_read_tokens,
                            cache_write_tokens,
                            turns,
                        });
                    }
                },
                None if !repaired && turns < max_turns => {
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
            input_tokens,
            output_tokens,
            cache_read_tokens,
            cache_write_tokens,
            turns,
        });
    }
    Err(format!(
        "exceeded {max_turns} tool-loop turns without a final answer"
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
) -> std::result::Result<LoopOk, String> {
    let base = provider.base_url.trim_end_matches('/');
    let mut url = format!("{base}/v1beta/models/{model}:generateContent");
    if let Some(k) = api_key {
        url.push_str(&format!("?key={k}"));
    }
    let tools = gemini_tools();
    let mut contents = vec![json!({
        "role": "user",
        "parts": [{"text": req.prompt}]
    })];
    let mut input_tokens = 0u64;
    let mut output_tokens = 0u64;
    let mut cache_read_tokens = 0u64;
    let mut turns = 0u32;
    let mut repaired = false;

    for _ in 0..max_turns {
        turns += 1;
        let mut body = json!({
            "systemInstruction": {"parts": [{"text": system_prompt}]},
            "contents": contents,
            "tools": [{"functionDeclarations": tools}],
        });
        if schema_val.is_some() {
            body["generationConfig"] = json!({"responseMimeType": "application/json"});
        }
        let mut call = agent.post(&url).header("Content-Type", "application/json");
        for (hk, hv) in &provider.headers {
            call = call.header(hk, hv);
        }
        let mut resp = call.send_json(&body).map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let text_body = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        if status >= 400 {
            return Err(format!("HTTP {status}: {text_body}"));
        }
        let v: Value = serde_json::from_str(&text_body)
            .map_err(|e| format!("invalid JSON from {url}: {e}"))?;
        if let Some(u) = v.get("usageMetadata") {
            input_tokens += u
                .get("promptTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            output_tokens += u
                .get("candidatesTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                + u.get("thoughtsTokenCount")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
            cache_read_tokens += u
                .get("cachedContentTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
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
                            input_tokens,
                            output_tokens,
                            cache_read_tokens,
                            cache_write_tokens: 0,
                            turns,
                        });
                    }
                    Err(errs) if !repaired && turns < max_turns => {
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
                            input_tokens,
                            output_tokens,
                            cache_read_tokens,
                            cache_write_tokens: 0,
                            turns,
                        });
                    }
                },
                None if !repaired && turns < max_turns => {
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
            input_tokens,
            output_tokens,
            cache_read_tokens,
            cache_write_tokens: 0,
            turns,
        });
    }
    Err(format!(
        "exceeded {max_turns} tool-loop turns without a final answer"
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
        if p.is_dir() {
            walk_files(base, &p, out, limit);
        } else if let Ok(rel) = p.strip_prefix(base) {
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
        let Ok(meta) = fs::metadata(&full) else {
            continue;
        };
        if meta.len() > 512_000 {
            continue;
        }
        let Ok(body) = fs::read_to_string(&full) else {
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
    if list
        .iter()
        .any(|a| a == "-c" || a.starts_with("--git-dir") || a.starts_with("--work-tree"))
    {
        return Err("git config/dir override flags are not allowed".into());
    }
    let out = crate::process::command("git")
        .args(&list)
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
}

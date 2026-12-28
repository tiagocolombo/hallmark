//! `hall mcp`: Model Context Protocol (MCP) server over stdio (ADR 0079).
//!
//! Exposes Hallmark's agent commands as standard MCP tools so any MCP-capable
//! coding harness (Claude Code, Antigravity CLI, Codex, OpenCode, Cursor…)
//! can drive Hallmark without shell-specific integrations.

use std::io::{BufRead, Write};
use std::path::Path;

use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};

use crate::error::Result;
use crate::output::{Mode, Render, Response};

const PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Serialize, JsonSchema)]
pub struct McpOut {
    pub protocol: String,
    pub tools: Vec<String>,
}

impl Render for McpOut {
    fn render(&self) -> String {
        format!(
            "Hallmark MCP server ({}) exposing {} tools: {}\n",
            self.protocol,
            self.tools.len(),
            self.tools.join(", ")
        )
    }
}

/// Lists the MCP tools offered by `hall mcp`.
pub fn tool_definitions() -> Vec<Value> {
    vec![
        tool(
            "hall_status",
            "List open Hallmark items or inspect one item by ID.",
            json!({
                "type": "object",
                "properties": {
                    "id": {"type": "string", "description": "Optional item ID (e.g. H-0042)"},
                    "all": {"type": "boolean", "description": "Include closed and dropped items"}
                }
            }),
        ),
        tool(
            "hall_new",
            "Plan a request and create a Hallmark item with its branch and worktree.",
            json!({
                "type": "object",
                "properties": {
                    "request": {"type": "string", "description": "The change request"},
                    "title": {"type": "string"},
                    "no_split": {"type": "boolean"}
                },
                "required": ["request"]
            }),
        ),
        tool(
            "hall_plan",
            "Inspect an existing plan (e.g. P-0001) or list open plans.",
            json!({
                "type": "object",
                "properties": {
                    "id": {"type": "string", "description": "Plan ID such as P-0001"},
                    "open": {"type": "boolean"}
                }
            }),
        ),
        tool(
            "hall_findings",
            "Read open review findings and failing checks for an item.",
            json!({
                "type": "object",
                "properties": {
                    "id": {"type": "string"},
                    "all": {"type": "boolean"}
                }
            }),
        ),
        tool(
            "hall_propose_ready",
            "Submit an item's work for automated checks and independent review.",
            json!({
                "type": "object",
                "properties": {
                    "id": {"type": "string"},
                    "summary": {"type": "string"},
                    "why": {"type": "string"},
                    "how": {"type": "string"},
                    "tested": {"type": "string"}
                },
                "required": ["summary"]
            }),
        ),
        tool(
            "hall_ask",
            "Ask the human operator a question; it lands in the Hallmark inbox.",
            json!({
                "type": "object",
                "properties": {
                    "question": {"type": "string"},
                    "item": {"type": "string"}
                },
                "required": ["question"]
            }),
        ),
        tool(
            "hall_attach",
            "Attach a file or URL to an item for its Gazette.",
            json!({
                "type": "object",
                "properties": {
                    "source": {"type": "string"},
                    "item": {"type": "string"},
                    "caption": {"type": "string"}
                },
                "required": ["source"]
            }),
        ),
        tool(
            "hall_threads",
            "List or inspect Q&A threads (findings, planning, questions).",
            json!({
                "type": "object",
                "properties": {
                    "target": {"type": "string", "description": "Item ID or thread ID (e.g. H-0042/F1)"}
                }
            }),
        ),
        tool(
            "hall_library_search",
            "Search the repository's Library learnings.",
            json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string"},
                    "limit": {"type": "integer", "minimum": 1}
                },
                "required": ["query"]
            }),
        ),
        tool(
            "hall_engines",
            "List available AI engines, subscriptions, API providers, and role routing.",
            json!({"type": "object", "properties": {}}),
        ),
        tool(
            "hall_explain",
            "Inspect the resolved engine, model, limits, skills, and schema for a role.",
            json!({
                "type": "object",
                "properties": {
                    "role": {"type": "string", "description": "reviewer, fixer, intake, librarian, or builder"},
                    "prompt": {"type": "boolean"}
                }
            }),
        ),
    ]
}

fn tool(name: &str, description: &str, input_schema: Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema,
    })
}

/// Runs the MCP JSON-RPC 2.0 server loop over stdio until EOF.
pub fn serve(cwd: &Path, list_only: bool) -> Result<Response> {
    if list_only {
        let names = tool_definitions()
            .into_iter()
            .filter_map(|t| t.get("name").and_then(Value::as_str).map(String::from))
            .collect();
        return Ok(Response::new(
            McpOut {
                protocol: PROTOCOL_VERSION.into(),
                tools: names,
            },
            vec!["hall setup mcp".into()],
        ));
    }
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    serve_io(cwd, stdin.lock(), stdout.lock());
    Ok(Response::raw(None))
}

/// Testable JSON-RPC 2.0 loop over arbitrary reader/writer.
pub fn serve_io<R: BufRead, W: Write>(cwd: &Path, mut reader: R, mut writer: W) {
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Some(reply) = handle_message(cwd, trimmed) {
                    let _ = writeln!(writer, "{reply}");
                    let _ = writer.flush();
                }
            }
        }
    }
}

/// Handles one JSON-RPC 2.0 request line. Returns `None` for notifications.
pub fn handle_message(cwd: &Path, raw: &str) -> Option<String> {
    let req: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(e) => {
            return Some(
                json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": {"code": -32700, "message": format!("parse error: {e}")}
                })
                .to_string(),
            );
        }
    };
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    // Notifications have no `id` and expect no reply.
    let id = id?;

    let response = match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "hallmark",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        }),
        "ping" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": tool_definitions() }
        }),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let (text, is_error) = call_tool(cwd, name, &args);
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{"type": "text", "text": text}],
                    "isError": is_error
                }
            })
        }
        other => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": -32601, "message": format!("method not found: {other}")}
        }),
    };
    Some(response.to_string())
}

fn call_tool(cwd: &Path, name: &str, args: &Value) -> (String, bool) {
    let cli_args = match build_cli_args(name, args) {
        Ok(a) => a,
        Err(e) => return (e, true),
    };
    match crate::cli::run_for_mcp(&cli_args, cwd) {
        Ok(resp) => {
            let s = resp.json_string(Mode::Json);
            (s, resp.exit != 0)
        }
        Err(e) => {
            let env = e.envelope();
            (serde_json::to_string(&env).unwrap_or(e.message), true)
        }
    }
}

fn build_cli_args(name: &str, args: &Value) -> std::result::Result<Vec<String>, String> {
    let str_arg = |k: &str| args.get(k).and_then(Value::as_str).map(String::from);
    let bool_arg = |k: &str| args.get(k).and_then(Value::as_bool).unwrap_or(false);
    let mut v = Vec::new();
    // Always emit flags first and terminate flag/subcommand parsing with `--`
    // before any user-controlled positional argument so leading `-` or subcommand
    // names (e.g. `apply`, `--all`) cannot inject flags or subcommands.
    match name {
        "hall_status" => {
            v.push("status".into());
            if bool_arg("all") {
                v.push("--all".into());
            }
            if let Some(id) = str_arg("id") {
                v.push("--".into());
                v.push(id);
            }
        }
        "hall_new" => {
            v.push("new".into());
            if let Some(t) = str_arg("title") {
                v.extend(["--title".into(), t]);
            }
            if bool_arg("no_split") {
                v.push("--no-split".into());
            }
            if let Some(req) = str_arg("request") {
                v.push("--".into());
                v.push(req);
            }
        }
        "hall_plan" => {
            v.push("plan".into());
            if let Some(id) = str_arg("id") {
                v.push("--".into());
                v.push(id);
            } else {
                let _ = bool_arg("open");
                v.push("--open".into());
            }
        }
        "hall_findings" => {
            v.push("findings".into());
            if bool_arg("all") {
                v.push("--all".into());
            }
            if let Some(id) = str_arg("id") {
                v.push("--".into());
                v.push(id);
            }
        }
        "hall_propose_ready" => {
            v.push("propose-ready".into());
            let summary = str_arg("summary").ok_or_else(|| "missing `summary`".to_string())?;
            v.extend(["--summary".into(), summary]);
            if let Some(w) = str_arg("why") {
                v.extend(["--why".into(), w]);
            }
            if let Some(h) = str_arg("how") {
                v.extend(["--how".into(), h]);
            }
            if let Some(t) = str_arg("tested") {
                v.extend(["--tested".into(), t]);
            }
            if let Some(id) = str_arg("id") {
                v.push("--".into());
                v.push(id);
            }
        }
        "hall_ask" => {
            v.push("ask".into());
            let q = str_arg("question").ok_or_else(|| "missing `question`".to_string())?;
            if let Some(i) = str_arg("item") {
                v.extend(["--item".into(), i]);
            }
            v.push("--".into());
            v.push(q);
        }
        "hall_attach" => {
            v.push("attach".into());
            let src = str_arg("source").ok_or_else(|| "missing `source`".to_string())?;
            if let Some(i) = str_arg("item") {
                v.extend(["--item".into(), i]);
            }
            if let Some(c) = str_arg("caption") {
                v.extend(["--caption".into(), c]);
            }
            v.push("--".into());
            v.push(src);
        }
        "hall_threads" => {
            v.push("threads".into());
            if let Some(t) = str_arg("target") {
                v.push("--".into());
                v.push(t);
            }
        }
        "hall_library_search" => {
            v.extend(["library".into(), "search".into()]);
            let q = str_arg("query").ok_or_else(|| "missing `query`".to_string())?;
            if let Some(lim) = args.get("limit").and_then(Value::as_u64) {
                v.extend(["--limit".into(), lim.to_string()]);
            }
            v.push("--".into());
            v.push(q);
        }
        "hall_engines" => {
            v.push("engines".into());
        }
        "hall_explain" => {
            v.push("explain".into());
            if bool_arg("prompt") {
                v.push("--prompt".into());
            }
            if let Some(r) = str_arg("role") {
                v.push("--".into());
                v.push(r);
            }
        }
        other => return Err(format!("unknown MCP tool `{other}`")),
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn mcp_initialize_and_tools_list_work() {
        let dir = tempfile::tempdir().unwrap();
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"hall_explain","arguments":{"role":"reviewer"}}}"#,
            "\n"
        );
        let mut out = Vec::new();
        serve_io(dir.path(), input.as_bytes(), &mut out);
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 3, "notification produces no reply: {text}");
        assert_eq!(lines[0]["id"], 1);
        assert_eq!(lines[0]["result"]["serverInfo"]["name"], "hallmark");
        assert_eq!(lines[1]["id"], 2);
        let tools = lines[1]["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().any(|t| t["name"] == "hall_status"));
        assert!(tools.iter().any(|t| t["name"] == "hall_engines"));
        assert_eq!(lines[2]["id"], 3);
        assert_eq!(lines[2]["result"]["isError"], false);
        let explain_text = lines[2]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(explain_text.contains("\"role\":\"reviewer\""));
    }

    #[test]
    fn build_cli_args_prevents_flag_and_subcommand_injection() {
        let parse = |name: &str, args: Value| -> crate::cli::Cli {
            let cli_args = build_cli_args(name, &args).unwrap();
            let mut argv = vec!["hall".to_string()];
            argv.extend(cli_args);
            crate::cli::Cli::try_parse_from(&argv).unwrap_or_else(|e| {
                panic!("failed to parse {argv:?}: {e}");
            })
        };

        // Leading-dash request must be parsed as positional request, not `--no-split`.
        let c = parse("hall_new", json!({"request": "--no-split", "title": "t"}));
        match c.cmd {
            Some(crate::cli::Cmd::New(a)) => {
                assert_eq!(a.request.as_deref(), Some("--no-split"));
                assert!(!a.no_split);
                assert_eq!(a.title.as_deref(), Some("t"));
            }
            other => panic!("unexpected cmd: {other:?}"),
        }

        // `id: "apply"` on hall_plan must stay a positional ID, never the `apply` subcommand.
        let c = parse("hall_plan", json!({"id": "apply"}));
        match c.cmd {
            Some(crate::cli::Cmd::Plan(a)) => {
                assert!(a.action.is_none(), "subcommand injected: {:?}", a.action);
                assert_eq!(a.requests, vec!["apply"]);
            }
            other => panic!("unexpected cmd: {other:?}"),
        }

        // Leading-dash status ID stays positional.
        let c = parse("hall_status", json!({"id": "--all"}));
        match c.cmd {
            Some(crate::cli::Cmd::Status(a)) => {
                assert_eq!(a.id.as_deref(), Some("--all"));
                assert!(!a.all);
            }
            other => panic!("unexpected cmd: {other:?}"),
        }

        // Leading-dash question / query / source stay positional.
        let c = parse("hall_ask", json!({"question": "--item", "item": "H-1"}));
        match c.cmd {
            Some(crate::cli::Cmd::Ask(a)) => {
                assert_eq!(a.question, "--item");
                assert_eq!(a.item.as_deref(), Some("H-1"));
            }
            other => panic!("unexpected cmd: {other:?}"),
        }
        let c = parse(
            "hall_library_search",
            json!({"query": "--proposed", "limit": 5}),
        );
        match c.cmd {
            Some(crate::cli::Cmd::Library(a)) => match a.action {
                crate::cli::LibraryAction::Search {
                    query,
                    limit,
                    proposed,
                    ..
                } => {
                    assert_eq!(query, "--proposed");
                    assert_eq!(limit, 5);
                    assert!(!proposed);
                }
                other => panic!("unexpected library action: {other:?}"),
            },
            other => panic!("unexpected cmd: {other:?}"),
        }
    }
}

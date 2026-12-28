//! Built-in TLA+ model checking and JSONL trace conformance (ADR 0097).
//!
//! Hallmark embeds `everystate` (pure Rust, zero JVM) so any repository gets
//! fast formal verification out of the box. Because `everystate` keeps its
//! parsed AST and string table for the life of the process ("one check per
//! process"), every check runs in a short-lived child process (`hall spec
//! _exec -- <args>`), giving clean heap isolation and memory caps (`-Xmx`).
//! When run as an Assay Office gate, `assayer::checks` enforces `gates_timeout`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::SpecRunner;
use crate::error::{HallError, Result};
use crate::paths;

/// One discovered `.tla` specification and its companion configs and traces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SpecEntry {
    /// Module name (file stem, e.g. `HallmarkLoop`).
    pub name: String,
    /// Path to the `.tla` file.
    pub tla: String,
    /// Path to the primary `.cfg` file.
    pub cfg: String,
    /// Companion negative mutation configs (`<Name>.neg.cfg`, `<Name>.neg.*.cfg`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub neg_cfgs: Vec<String>,
    /// Matching JSONL trace files under `[specs] traces`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub traces: Vec<String>,
    /// Invariants declared in the primary `.cfg`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invariants: Vec<String>,
    /// Temporal properties declared in the primary `.cfg`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<String>,
}

/// Everything found under `[specs] dir` and `[specs] traces`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Discovered {
    pub specs: Vec<SpecEntry>,
    /// `.tla` files with no matching `<Name>.cfg` (helper modules).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modules_without_cfg: Vec<String>,
}

/// One step of a condensed counterexample trace. Step 1 holds the initial
/// state; later steps hold only variables whose values changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TraceStep {
    pub step: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    pub changes: BTreeMap<String, String>,
}

/// Result of running model checking on one `.tla` + `.cfg` pair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CheckResult {
    pub name: String,
    pub tla: String,
    pub cfg: String,
    pub passed: bool,
    /// ok | invariant | liveness | deadlock | dead_action | error
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub violated: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub generated: u64,
    pub distinct: u64,
    pub depth: u64,
    /// Actions with `generated == 0` when coverage checking is enabled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dead_actions: Vec<String>,
    /// Minimal state-by-state diff trace when a property is violated.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trace: Vec<TraceStep>,
    pub duration_ms: u64,
}

/// Result of running an anti-vacuity mutation proof (`*.neg.cfg`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NegResult {
    pub name: String,
    pub tla: String,
    pub cfg: String,
    /// True only when the model checker caught a violation (safety, liveness
    /// or deadlock) on the broken mutation.
    pub passed: bool,
    /// What the checker reported (`invariant`, `liveness`, `deadlock`, `ok`, `error`).
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caught: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub duration_ms: u64,
}

/// Result of running `hall spec conform` on one JSONL execution trace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConformResult {
    pub tla: String,
    pub cfg: String,
    pub trace: String,
    pub passed: bool,
    /// conforms | mismatch | invariant | property | error
    pub status: String,
    pub observations: u64,
    pub matched: u64,
    pub candidates: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nearest: Vec<Value>,
    pub duration_ms: u64,
}

/// Options for running model checks.
#[derive(Debug, Clone)]
pub struct CheckOpts {
    pub runner: SpecRunner,
    pub max_memory: String,
    pub workers: String,
    pub check_coverage: bool,
}

impl Default for CheckOpts {
    fn default() -> Self {
        CheckOpts {
            runner: SpecRunner::Builtin,
            max_memory: "512m".into(),
            workers: "auto".into(),
            check_coverage: true,
        }
    }
}

/// Executes the embedded `everystate` engine in the current process and never
/// returns. Only called by the hidden `hall spec _exec` subprocess so each
/// model check runs in an isolated process heap with a large worker stack.
pub fn exec_embedded(args: &[String]) -> ! {
    const STACK: usize = 64 << 20;
    let argv = args.to_vec();
    let child = std::thread::Builder::new()
        .name("everystate".into())
        .stack_size(STACK)
        .spawn(move || {
            everystate::set_stack_limit(STACK - (4 << 20));
            let host = Rc::new(everystate::NativeHost);
            let code = everystate::run_cli(&argv, host, &[]);
            use std::io::Write;
            let _ = std::io::stdout().flush();
            let _ = std::io::stderr().flush();
            everystate::exit_now(code);
        })
        .expect("failed to start everystate worker thread");
    let _ = child.join();
    std::process::exit(1);
}

/// Discovers runnable `.tla` + `.cfg` specs, companion `.neg.cfg` files, and
/// matching `.jsonl` traces.
pub fn discover(specs_dir: &Path, traces_dir: &Path) -> Discovered {
    let mut out = Discovered::default();
    let Ok(rd) = std::fs::read_dir(specs_dir) else {
        return out;
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();

    let all_cfgs: Vec<PathBuf> = entries
        .iter()
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("cfg"))
        .cloned()
        .collect();

    let all_traces: Vec<PathBuf> = std::fs::read_dir(traces_dir)
        .ok()
        .map(|rd| {
            let mut v: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("jsonl"))
                .collect();
            v.sort();
            v
        })
        .unwrap_or_default();

    for path in entries {
        if path.extension().and_then(|x| x.to_str()) != Some("tla") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let cfg = specs_dir.join(format!("{stem}.cfg"));
        if !cfg.is_file() {
            out.modules_without_cfg.push(paths::display(&path));
            continue;
        }
        let neg_prefix = format!("{stem}.neg.");
        let neg_cfgs: Vec<String> = all_cfgs
            .iter()
            .filter(|c| {
                c.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n == format!("{stem}.neg.cfg") || n.starts_with(&neg_prefix))
            })
            .map(|p| paths::display(p))
            .collect();

        let trace_exact = format!("{stem}.jsonl");
        let trace_prefix = format!("{stem}.");
        let traces: Vec<String> = all_traces
            .iter()
            .filter(|t| {
                t.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n == trace_exact || n.starts_with(&trace_prefix))
            })
            .map(|p| paths::display(p))
            .collect();

        let (invariants, properties) = parse_cfg_names(&cfg);
        out.specs.push(SpecEntry {
            name: stem.to_string(),
            tla: paths::display(&path),
            cfg: paths::display(&cfg),
            neg_cfgs,
            traces,
            invariants,
            properties,
        });
    }
    out
}

/// Discovers runnable `.tla` + `.cfg` specs and their `.neg.cfg` files from a
/// git commit `rev` (never reading the working tree on disk; ADR 0012).
pub fn discover_at_rev(repo_dir: &Path, rev: &str, specs_dir: &str) -> Discovered {
    let mut out = Discovered::default();
    let dir = specs_dir
        .trim()
        .trim_start_matches("./")
        .trim_end_matches('/');
    if dir.is_empty() {
        return out;
    }
    let tree = format!("{rev}:{dir}");
    let Ok(listing) = crate::git::run(repo_dir, &["ls-tree", "--name-only", &tree]) else {
        return out;
    };
    let mut names: Vec<String> = listing
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect();
    names.sort();

    let cfgs: Vec<&String> = names.iter().filter(|n| n.ends_with(".cfg")).collect();
    for name in &names {
        let Some(stem) = name.strip_suffix(".tla") else {
            continue;
        };
        let cfg_name = format!("{stem}.cfg");
        if !cfgs.iter().any(|c| c.as_str() == cfg_name) {
            out.modules_without_cfg.push(format!("{dir}/{name}"));
            continue;
        }
        let neg_exact = format!("{stem}.neg.cfg");
        let neg_prefix = format!("{stem}.neg.");
        let neg_cfgs: Vec<String> = cfgs
            .iter()
            .filter(|c| c.as_str() == neg_exact || c.starts_with(&neg_prefix))
            .map(|c| format!("{dir}/{c}"))
            .collect();
        let cfg_path = format!("{dir}/{cfg_name}");
        let (invariants, properties) = crate::assayer::base::show(repo_dir, rev, &cfg_path)
            .map(|t| parse_cfg_names_str(&t))
            .unwrap_or_default();
        out.specs.push(SpecEntry {
            name: stem.to_string(),
            tla: format!("{dir}/{name}"),
            cfg: cfg_path,
            neg_cfgs,
            traces: Vec::new(),
            invariants,
            properties,
        });
    }
    out
}

/// Whether commit `rev` contains at least one runnable `.tla` + `.cfg` pair
/// under `specs_dir`.
pub fn has_runnable_spec_at_rev(repo_dir: &Path, rev: &str, specs_dir: &str) -> bool {
    !discover_at_rev(repo_dir, rev, specs_dir).specs.is_empty()
}

/// Parses `INVARIANT` / `INVARIANTS` and `PROPERTY` / `PROPERTIES` names
/// declared in a TLC `.cfg` file.
pub fn parse_cfg_names(cfg: &Path) -> (Vec<String>, Vec<String>) {
    let Ok(text) = std::fs::read_to_string(cfg) else {
        return (Vec::new(), Vec::new());
    };
    parse_cfg_names_str(&text)
}

pub fn parse_cfg_names_str(text: &str) -> (Vec<String>, Vec<String>) {
    #[derive(Clone, Copy)]
    enum Section {
        None,
        Inv,
        Prop,
    }
    let mut section = Section::None;
    let mut invs = Vec::new();
    let mut props = Vec::new();
    let keywords = [
        "SPECIFICATION",
        "INIT",
        "NEXT",
        "CONSTANT",
        "CONSTANTS",
        "CONSTRAINT",
        "CONSTRAINTS",
        "ACTION_CONSTRAINT",
        "ACTION_CONSTRAINTS",
        "SYMMETRY",
        "VIEW",
        "ALIAS",
        "POSTCONDITION",
        "CHECK_DEADLOCK",
    ];
    for raw in text.lines() {
        let line = raw.split("\\*").next().unwrap_or(raw).trim();
        if line.is_empty() {
            continue;
        }
        let mut tokens = line.split_whitespace();
        let Some(first) = tokens.next() else {
            continue;
        };
        if matches!(first, "INVARIANT" | "INVARIANTS") {
            section = Section::Inv;
            for tok in tokens {
                if !invs.iter().any(|x| x == tok) {
                    invs.push(tok.to_string());
                }
            }
            continue;
        }
        if matches!(first, "PROPERTY" | "PROPERTIES") {
            section = Section::Prop;
            for tok in tokens {
                if !props.iter().any(|x| x == tok) {
                    props.push(tok.to_string());
                }
            }
            continue;
        }
        if keywords.contains(&first) {
            section = Section::None;
            continue;
        }
        match section {
            Section::Inv => {
                if !invs.iter().any(|x| x == first) {
                    invs.push(first.to_string());
                }
            }
            Section::Prop => {
                if !props.iter().any(|x| x == first) {
                    props.push(first.to_string());
                }
            }
            Section::None => {}
        }
    }
    (invs, props)
}

/// Runs one TLA+ specification check in an isolated child process.
pub fn check_one(tla: &Path, cfg: &Path, opts: &CheckOpts, cwd: &Path) -> Result<CheckResult> {
    let name = tla
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("spec")
        .to_string();
    let mut args = Vec::new();
    if opts.runner == SpecRunner::Builtin {
        if !opts.workers.is_empty() {
            args.push("-workers".into());
            args.push(opts.workers.clone());
        }
        if !opts.max_memory.is_empty() {
            args.push(format!("-Xmx{}", opts.max_memory));
        }
        args.push("-json".into());
        if opts.check_coverage {
            args.push("-coverage".into());
            args.push("1".into());
        }
    }
    args.push("-config".into());
    args.push(cfg.to_string_lossy().to_string());
    args.push(tla.to_string_lossy().to_string());

    let (code, stdout, stderr, duration_ms) = run_checker(opts.runner, &args, cwd)?;

    if opts.runner != SpecRunner::Builtin {
        let passed = code == 0;
        let msg = if passed {
            None
        } else {
            let combined = format!("{stdout}\n{stderr}").trim().to_string();
            Some(if combined.is_empty() {
                format!("{} exited with status {code}", opts.runner.as_str())
            } else {
                combined
            })
        };
        return Ok(CheckResult {
            name,
            tla: paths::display(tla),
            cfg: paths::display(cfg),
            passed,
            status: if passed { "ok".into() } else { "error".into() },
            violated: None,
            message: msg,
            generated: 0,
            distinct: 0,
            depth: 0,
            dead_actions: Vec::new(),
            trace: Vec::new(),
            duration_ms,
        });
    }

    Ok(parse_check_json(
        &name,
        tla,
        cfg,
        code,
        &stdout,
        &stderr,
        opts.check_coverage,
        duration_ms,
    ))
}

/// Runs an anti-vacuity negative mutation config: passes only when the model
/// checker catches a safety, liveness, or deadlock violation.
pub fn verify_neg_one(
    tla: &Path,
    neg_cfg: &Path,
    opts: &CheckOpts,
    cwd: &Path,
) -> Result<NegResult> {
    let name = neg_cfg
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("neg")
        .to_string();
    let mut args = Vec::new();
    if opts.runner == SpecRunner::Builtin {
        if !opts.max_memory.is_empty() {
            args.push(format!("-Xmx{}", opts.max_memory));
        }
        args.push("-json".into());
    }
    args.push("-config".into());
    args.push(neg_cfg.to_string_lossy().to_string());
    args.push(tla.to_string_lossy().to_string());

    let (code, stdout, stderr, duration_ms) = run_checker(opts.runner, &args, cwd)?;
    let parsed = last_json_line(&stdout);
    let status = parsed
        .as_ref()
        .and_then(|v| v.get("status"))
        .and_then(Value::as_str)
        .unwrap_or(if code == 0 { "ok" } else { "error" })
        .to_string();
    let violated_name = parsed
        .as_ref()
        .and_then(|v| v.get("name"))
        .and_then(Value::as_str)
        .map(String::from);

    let caught_violation =
        matches!(status.as_str(), "invariant" | "liveness" | "deadlock") || matches!(code, 11..=13);

    let message = if caught_violation {
        None
    } else if code == 0 || status == "ok" {
        Some(format!(
            "vacuous spec: broken mutation {} passed with no violation — strengthen the invariants or the mutation",
            paths::display(neg_cfg)
        ))
    } else {
        let detail = parsed
            .as_ref()
            .and_then(|v| v.get("message"))
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| {
                let raw = format!("{stdout}\n{stderr}").trim().to_string();
                if raw.is_empty() {
                    format!("checker exited with status {code}")
                } else {
                    raw
                }
            });
        Some(format!(
            "mutation check errored instead of finding a violation: {detail}"
        ))
    };

    Ok(NegResult {
        name,
        tla: paths::display(tla),
        cfg: paths::display(neg_cfg),
        passed: caught_violation,
        status,
        caught: if caught_violation {
            violated_name.or_else(|| {
                Some(if code == 11 {
                    "deadlock".into()
                } else {
                    "violation".into()
                })
            })
        } else {
            None
        },
        message,
        duration_ms,
    })
}

/// Runs `everystate conform` on a JSONL execution trace against a TLA+ spec.
pub fn conform_one(
    tla: &Path,
    cfg: &Path,
    trace: &Path,
    hidden: u32,
    stutter: bool,
    cwd: &Path,
) -> Result<ConformResult> {
    let mut args = vec![
        "conform".to_string(),
        "-json".to_string(),
        "-config".to_string(),
        cfg.to_string_lossy().to_string(),
        "-trace".to_string(),
        trace.to_string_lossy().to_string(),
    ];
    if hidden > 0 {
        args.push("-hidden".into());
        args.push(hidden.to_string());
    }
    if stutter {
        args.push("-stutter".into());
    }
    args.push(tla.to_string_lossy().to_string());

    let (code, stdout, stderr, duration_ms) = run_checker(SpecRunner::Builtin, &args, cwd)?;
    let parsed = last_json_line(&stdout);
    let Some(v) = parsed else {
        let raw = format!("{stdout}\n{stderr}").trim().to_string();
        return Ok(ConformResult {
            tla: paths::display(tla),
            cfg: paths::display(cfg),
            trace: paths::display(trace),
            passed: false,
            status: "error".into(),
            observations: 0,
            matched: 0,
            candidates: 0,
            line: None,
            message: Some(if raw.is_empty() {
                format!("conform exited with status {code}")
            } else {
                raw
            }),
            nearest: Vec::new(),
            duration_ms,
        });
    };

    let status = v
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("error")
        .to_string();
    let passed = code == 0 && status == "conforms";
    let observations = v.get("observations").and_then(Value::as_u64).unwrap_or(0);
    let matched = v.get("matched").and_then(Value::as_u64).unwrap_or(0);
    let candidates = v.get("candidates").and_then(Value::as_u64).unwrap_or(0);
    let line = v.get("line").and_then(Value::as_u64);
    let message = v.get("message").and_then(Value::as_str).map(String::from);
    let nearest = v
        .get("nearest")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    Ok(ConformResult {
        tla: paths::display(tla),
        cfg: paths::display(cfg),
        trace: paths::display(trace),
        passed,
        status,
        observations,
        matched,
        candidates,
        line,
        message,
        nearest,
        duration_ms,
    })
}

fn run_checker(
    runner: SpecRunner,
    args: &[String],
    cwd: &Path,
) -> Result<(i32, String, String, u64)> {
    let start = Instant::now();
    let mut cmd = match runner {
        SpecRunner::Builtin => {
            let exe = std::env::current_exe().map_err(|e| HallError::internal(e.to_string()))?;
            let mut c = crate::process::command(&exe);
            c.args(["spec", "_exec", "--"]);
            c.args(args);
            c
        }
        SpecRunner::Tlx => {
            let mut c = crate::process::command("tlx");
            c.arg("check");
            c.args(args);
            c
        }
        SpecRunner::Tlc => {
            let mut c = crate::process::command("tlc");
            c.args(args);
            c
        }
    };
    cmd.current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .env("HALL_NO_HOOKS", "1");
    let out = cmd.output().map_err(|e| {
        HallError::new(
            crate::error::ErrorCode::CommandFailed,
            format!("could not run TLA+ checker ({}): {e}", runner.as_str()),
        )
        .next(["hall doctor", "hall config set specs.runner builtin"])
    })?;
    let ms = start.elapsed().as_millis() as u64;
    let code = out.status.code().unwrap_or(1);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    Ok((code, stdout, stderr, ms))
}

#[allow(clippy::too_many_arguments)]
fn parse_check_json(
    name: &str,
    tla: &Path,
    cfg: &Path,
    code: i32,
    stdout: &str,
    stderr: &str,
    check_coverage: bool,
    duration_ms: u64,
) -> CheckResult {
    let Some(v) = last_json_line(stdout) else {
        let raw = format!("{stdout}\n{stderr}").trim().to_string();
        return CheckResult {
            name: name.to_string(),
            tla: paths::display(tla),
            cfg: paths::display(cfg),
            passed: false,
            status: "error".into(),
            violated: None,
            message: Some(if raw.is_empty() {
                format!("checker exited with status {code}")
            } else {
                raw
            }),
            generated: 0,
            distinct: 0,
            depth: 0,
            dead_actions: Vec::new(),
            trace: Vec::new(),
            duration_ms,
        };
    };

    let mut status = v
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or(if code == 0 { "ok" } else { "error" })
        .to_string();
    let violated = v.get("name").and_then(Value::as_str).map(String::from);
    let mut message = v.get("message").and_then(Value::as_str).map(String::from);
    let generated = v.get("generated").and_then(Value::as_u64).unwrap_or(0);
    let distinct = v.get("distinct").and_then(Value::as_u64).unwrap_or(0);
    let depth = v.get("depth").and_then(Value::as_u64).unwrap_or(0);
    let trace = condense_trace(&v);

    let dead_actions: Vec<String> = if check_coverage && status == "ok" {
        v.get("coverage")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter(|c| c.get("generated").and_then(Value::as_u64) == Some(0))
                    .filter_map(|c| c.get("label").and_then(Value::as_str))
                    .map(short_action_label)
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let mut passed = code == 0 && status == "ok";
    if passed && !dead_actions.is_empty() {
        passed = false;
        status = "dead_action".into();
        message = Some(format!(
            "unreachable TLA+ action{} (generated 0 states): {}",
            if dead_actions.len() == 1 { "" } else { "s" },
            dead_actions.join(", ")
        ));
    }

    CheckResult {
        name: name.to_string(),
        tla: paths::display(tla),
        cfg: paths::display(cfg),
        passed,
        status,
        violated,
        message,
        generated,
        distinct,
        depth,
        dead_actions,
        trace,
        duration_ms,
    }
}

/// Turns `<ActionName line 42, col 1 ...>` into `ActionName (line 42)`.
fn short_action_label(label: &str) -> String {
    let trimmed = label.trim().trim_start_matches('<').trim_end_matches('>');
    let mut parts = trimmed.split_whitespace();
    let Some(name) = parts.next() else {
        return label.to_string();
    };
    if let Some(rest) = trimmed.strip_prefix(name)
        && let Some(idx) = rest.find("line ")
    {
        let num: String = rest[idx + 5..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if !num.is_empty() {
            return format!("{name} (line {num})");
        }
    }
    name.to_string()
}

/// Condenses `everystate`'s full-state trace array into minimal state diffs.
pub fn condense_trace(v: &Value) -> Vec<TraceStep> {
    let Some(arr) = v.get("trace").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(arr.len());
    let mut prev: BTreeMap<String, String> = BTreeMap::new();
    for (idx, item) in arr.iter().enumerate() {
        let action = item.get("action").and_then(Value::as_str).map(String::from);
        let mut current: BTreeMap<String, String> = BTreeMap::new();
        if let Some(obj) = item.get("state").and_then(Value::as_object) {
            for (k, val) in obj {
                let s = match val {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                current.insert(k.clone(), s);
            }
        }
        let changes = if idx == 0 {
            current.clone()
        } else {
            current
                .iter()
                .filter(|(k, val)| prev.get(*k) != Some(*val))
                .map(|(k, val)| (k.clone(), val.clone()))
                .collect()
        };
        prev = current;
        out.push(TraceStep {
            step: idx + 1,
            action,
            changes,
        });
    }
    out
}

fn last_json_line(stdout: &str) -> Option<Value> {
    stdout
        .lines()
        .rev()
        .map(str::trim)
        .filter(|l| l.starts_with('{'))
        .find_map(|l| serde_json::from_str::<Value>(l).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cfg_invariants_and_properties() {
        let cfg = r#"
SPECIFICATION FairSpec
\* comment
CONSTANTS
    Workers = {"w1", "w2"}
INVARIANTS
    TypeOK
    NoDoubleShip \* inline comment
    OnlyHallmarkedCommitShips
PROPERTIES
    EventuallyTerminates
"#;
        let (invs, props) = parse_cfg_names_str(cfg);
        assert_eq!(
            invs,
            vec!["TypeOK", "NoDoubleShip", "OnlyHallmarkedCommitShips"]
        );
        assert_eq!(props, vec!["EventuallyTerminates"]);
    }

    #[test]
    fn condenses_trace_to_variable_diffs() {
        let raw = serde_json::json!({
            "trace": [
                {"action": null, "state": {"sha": "1", "state": "\"Development\""}},
                {"action": "Ready", "state": {"sha": "1", "state": "\"Checks\""}},
                {"action": "PullBack", "state": {"sha": "2", "state": "\"Development\""}}
            ]
        });
        let steps = condense_trace(&raw);
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].changes.len(), 2);
        assert_eq!(steps[1].action.as_deref(), Some("Ready"));
        assert_eq!(steps[1].changes.len(), 1);
        assert_eq!(
            steps[1].changes.get("state").map(String::as_str),
            Some("\"Checks\"")
        );
        assert_eq!(steps[2].changes.len(), 2);
    }

    #[test]
    fn shortens_action_labels() {
        assert_eq!(
            short_action_label(
                "<DiscardStale line 178, col 1 to line 178, col 15 of module HallmarkLoop>"
            ),
            "DiscardStale (line 178)"
        );
    }
}

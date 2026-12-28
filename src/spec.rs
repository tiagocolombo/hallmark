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

/// One invariant or temporal property mapped to code/tests and traces (ADR 0098).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct InvariantMapping {
    pub spec: String,
    pub name: String,
    /// `invariant` or `property`
    pub kind: String,
    pub mapped: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub traces: Vec<String>,
}

/// Result of mechanically checking that every declared non-type invariant and
/// temporal property is pinned in code/tests or covered by a companion trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AuditResult {
    pub passed: bool,
    pub total: usize,
    pub mapped: usize,
    pub unmapped: usize,
    pub mappings: Vec<InvariantMapping>,
}

/// One documented action parsed from a TLA+ specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActionDoc {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub from_states: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to_states: Vec<String>,
}

/// One documented invariant or temporal property parsed from a TLA+ spec.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct InvariantDoc {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub formula: String,
}

/// Deterministic plain-English summary and Mermaid state diagram extracted
/// directly from a `.tla` + `.cfg` specification (ADR 0098).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpecExplain {
    pub name: String,
    pub tla: String,
    pub cfg: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constants: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<ActionDoc>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invariants: Vec<InvariantDoc>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<InvariantDoc>,
    pub mermaid: String,
    pub markdown: String,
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

/// Boilerplate type invariants excluded from code/test traceability checks.
fn is_type_invariant(name: &str) -> bool {
    matches!(name, "TypeOK" | "TypeInvariant" | "TypeInv")
}

/// Deterministically checks that every non-type `INVARIANT` and `PROPERTY`
/// declared across `discovered` specs is referenced in repository source/test
/// files (outside `specs_dir`, `traces_dir`, and `docs/`) or covered by at
/// least one companion JSONL trace.
pub fn audit_invariants(
    repo_root: &Path,
    specs_dir: &Path,
    traces_dir: &Path,
    discovered: &Discovered,
) -> AuditResult {
    let candidates = collect_code_files(repo_root, specs_dir, traces_dir);
    let mut loaded: Vec<(String, String)> = Vec::new();
    for (rel, abs) in candidates {
        if let Ok(meta) = std::fs::metadata(&abs)
            && meta.len() <= 512 * 1024
            && let Ok(text) = std::fs::read_to_string(&abs)
        {
            loaded.push((rel, text));
        }
    }

    let mut mappings = Vec::new();
    for entry in &discovered.specs {
        let items = entry
            .invariants
            .iter()
            .filter(|n| !is_type_invariant(n))
            .map(|n| (n.as_str(), "invariant"))
            .chain(entry.properties.iter().map(|n| (n.as_str(), "property")));
        for (name, kind) in items {
            let mut refs = Vec::new();
            for (rel, text) in &loaded {
                if let Some(idx) = text.lines().position(|line| contains_ident(line, name)) {
                    refs.push(format!("{rel}:{}", idx + 1));
                    if refs.len() >= 20 {
                        break;
                    }
                }
            }
            let mapped = !refs.is_empty() || !entry.traces.is_empty();
            mappings.push(InvariantMapping {
                spec: entry.name.clone(),
                name: name.to_string(),
                kind: kind.to_string(),
                mapped,
                references: refs,
                traces: entry.traces.clone(),
            });
        }
    }

    let total = mappings.len();
    let mapped = mappings.iter().filter(|m| m.mapped).count();
    let unmapped = total - mapped;
    AuditResult {
        passed: unmapped == 0,
        total,
        mapped,
        unmapped,
        mappings,
    }
}

fn contains_ident(line: &str, ident: &str) -> bool {
    if ident.is_empty() {
        return false;
    }
    let is_id = |c: char| c.is_ascii_alphanumeric() || c == '_';
    line.match_indices(ident).any(|(pos, _)| {
        let before = line[..pos].chars().next_back();
        let after = line[pos + ident.len()..].chars().next();
        !before.is_some_and(is_id) && !after.is_some_and(is_id)
    })
}

fn collect_code_files(
    repo_root: &Path,
    specs_dir: &Path,
    traces_dir: &Path,
) -> Vec<(String, PathBuf)> {
    let norm_root = paths::normalize(repo_root);
    let rel_prefix = |p: &Path| -> Option<String> {
        let n = paths::normalize(p);
        n.strip_prefix(&norm_root)
            .ok()
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .map(|s| s.trim_matches('/').to_string())
            .filter(|s| !s.is_empty())
    };
    let specs_rel = rel_prefix(specs_dir);
    let traces_rel = rel_prefix(traces_dir);

    let excluded = |rel: &str| -> bool {
        let rel = rel.trim_start_matches("./");
        if rel.is_empty()
            || rel.starts_with(".git/")
            || rel.starts_with("target/")
            || rel.starts_with("node_modules/")
            || rel.starts_with(".hallmark/")
            || rel.starts_with("docs/")
            || rel.ends_with(".md")
            || rel.ends_with(".tla")
            || rel.ends_with(".cfg")
            || rel.ends_with(".jsonl")
            || rel.ends_with(".lock")
            || rel.ends_with(".snap")
        {
            return true;
        }
        for pref in [&specs_rel, &traces_rel].into_iter().flatten() {
            if rel == pref.as_str() || rel.starts_with(&format!("{pref}/")) {
                return true;
            }
        }
        false
    };

    let mut files: Vec<String> = Vec::new();
    let mut from_git = false;
    if let Ok(tracked) = crate::git::run(repo_root, &["ls-files"]) {
        from_git = true;
        files.extend(
            tracked
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(String::from),
        );
        if let Ok(untracked) =
            crate::git::run(repo_root, &["ls-files", "--others", "--exclude-standard"])
        {
            files.extend(
                untracked
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(String::from),
            );
        }
    }
    if !from_git {
        walk_non_git(repo_root, repo_root, &mut files);
    }
    files.sort();
    files.dedup();
    files
        .into_iter()
        .filter(|rel| !excluded(rel))
        .map(|rel| {
            let abs = repo_root.join(&rel);
            (rel, abs)
        })
        .filter(|(_, abs)| abs.is_file())
        .collect()
}

fn walk_non_git(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if matches!(
                name.as_ref(),
                ".git" | "target" | "node_modules" | ".hallmark" | "docs"
            ) {
                continue;
            }
            walk_non_git(root, &path, out);
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// Parses a `.tla` + `.cfg` pair and produces a deterministic plain-English
/// invariant summary and Mermaid `stateDiagram-v2` (ADR 0098).
pub fn explain_one(tla: &Path, cfg: &Path) -> Result<SpecExplain> {
    let tla_text = std::fs::read_to_string(tla)
        .map_err(|e| HallError::usage(format!("could not read {}: {e}", paths::display(tla))))?;
    let cfg_text = std::fs::read_to_string(cfg)
        .map_err(|e| HallError::usage(format!("could not read {}: {e}", paths::display(cfg))))?;
    let name = tla
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("spec")
        .to_string();
    Ok(explain_str(
        &name,
        &paths::display(tla),
        &paths::display(cfg),
        &tla_text,
        &cfg_text,
    ))
}

#[derive(Debug, Clone)]
struct ParsedOp {
    description: String,
    body: String,
}

/// Pure parser backing [`explain_one`]: deterministic plain-English summary
/// and Mermaid `stateDiagram-v2` directly from TLA+ and `.cfg` source.
pub fn explain_str(
    name: &str,
    tla_path: &str,
    cfg_path: &str,
    tla_text: &str,
    cfg_text: &str,
) -> SpecExplain {
    let summary = extract_module_comment(tla_text);
    let constants = extract_decl_list(tla_text, &["CONSTANT", "CONSTANTS"]);
    let variables = extract_decl_list(tla_text, &["VARIABLE", "VARIABLES"]);
    let ops = parse_operators(tla_text);
    let (inv_names, prop_names) = parse_cfg_names_str(cfg_text);

    let mut states = ops
        .get("States")
        .map(|op| extract_quoted_strings(&op.body))
        .unwrap_or_default();

    let init_state = ops
        .get("Init")
        .and_then(|op| extract_state_eq(&op.body, "state").into_iter().next());
    if let Some(ref s) = init_state
        && !states.contains(s)
    {
        states.push(s.clone());
    }

    let action_names = ops
        .get("Next")
        .map(|op| extract_next_actions(&op.body))
        .unwrap_or_default();

    let mut actions = Vec::new();
    for act in action_names {
        let Some(op) = ops.get(&act) else {
            continue;
        };
        let mut from_states = extract_from_states(&op.body, &states);
        let mut to_states = extract_state_eq(&op.body, "state'");
        from_states.sort();
        from_states.dedup();
        to_states.sort();
        to_states.dedup();
        for s in from_states.iter().chain(to_states.iter()) {
            if !states.contains(s) {
                states.push(s.clone());
            }
        }
        actions.push(ActionDoc {
            name: act,
            description: op.description.clone(),
            from_states,
            to_states,
        });
    }

    let make_doc = |n: &String| -> InvariantDoc {
        match ops.get(n) {
            Some(op) => InvariantDoc {
                name: n.clone(),
                description: op.description.clone(),
                formula: normalize_formula(&op.body),
            },
            None => InvariantDoc {
                name: n.clone(),
                description: String::new(),
                formula: String::new(),
            },
        }
    };
    let invariants: Vec<InvariantDoc> = inv_names.iter().map(make_doc).collect();
    let properties: Vec<InvariantDoc> = prop_names.iter().map(make_doc).collect();

    let mermaid = build_mermaid(&states, init_state.as_deref(), &actions);
    let markdown = build_explain_markdown(
        name,
        tla_path,
        &summary,
        &constants,
        &variables,
        &invariants,
        &properties,
        &actions,
        &mermaid,
    );

    SpecExplain {
        name: name.to_string(),
        tla: tla_path.to_string(),
        cfg: cfg_path.to_string(),
        summary,
        constants,
        variables,
        states,
        actions,
        invariants,
        properties,
        mermaid,
        markdown,
    }
}

fn extract_module_comment(tla: &str) -> String {
    let Some(start) = tla.find("(*") else {
        return String::new();
    };
    let rest = &tla[start + 2..];
    let Some(end) = rest.find("*)") else {
        return String::new();
    };
    rest[..end]
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn extract_decl_list(tla: &str, keywords: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut active = false;
    let stop_words = [
        "EXTENDS",
        "CONSTANT",
        "CONSTANTS",
        "VARIABLE",
        "VARIABLES",
        "ASSUME",
        "THEOREM",
        "LOCAL",
        "INSTANCE",
    ];
    for raw in tla.lines() {
        let line = raw.split("\\*").next().unwrap_or(raw).trim();
        if line.is_empty() || line.starts_with("(*") || line.starts_with("====") {
            if active && line.is_empty() {
                active = false;
            }
            continue;
        }
        let first = line.split_whitespace().next().unwrap_or("");
        if keywords.contains(&first) {
            active = true;
            let rest = line[first.len()..].trim();
            collect_ident_tokens(rest, &mut out);
            continue;
        }
        if active {
            if line.contains("==") || stop_words.contains(&first) {
                active = false;
                continue;
            }
            collect_ident_tokens(line, &mut out);
        }
    }
    out
}

fn collect_ident_tokens(s: &str, out: &mut Vec<String>) {
    for part in s.split(',') {
        let tok = part.split_whitespace().next().unwrap_or("");
        if !tok.is_empty()
            && tok.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !out.iter().any(|x| x == tok)
        {
            out.push(tok.to_string());
        }
    }
}

fn parse_operators(tla: &str) -> BTreeMap<String, ParsedOp> {
    let mut ops = BTreeMap::new();
    let mut comment_buf: Vec<String> = Vec::new();
    let mut current: Option<(String, String, Vec<String>)> = None;
    let mut in_block_comment = false;

    let flush = |cur: &mut Option<(String, String, Vec<String>)>,
                 ops: &mut BTreeMap<String, ParsedOp>| {
        if let Some((name, desc, body_lines)) = cur.take() {
            let body = body_lines.join("\n").trim().to_string();
            ops.insert(
                name,
                ParsedOp {
                    description: desc,
                    body,
                },
            );
        }
    };

    for raw in tla.lines() {
        let trimmed = raw.trim();
        if in_block_comment {
            if trimmed.contains("*)") {
                in_block_comment = false;
            }
            continue;
        }
        if trimmed.starts_with("(*") {
            if !trimmed.contains("*)") {
                in_block_comment = true;
            }
            flush(&mut current, &mut ops);
            comment_buf.clear();
            continue;
        }
        if trimmed.starts_with("----") || trimmed.starts_with("====") {
            flush(&mut current, &mut ops);
            comment_buf.clear();
            continue;
        }
        if let Some(c) = trimmed.strip_prefix("\\*") {
            // An indented `\*` comment inside an operator body is an inline
            // remark, not a new top-level operator's doc comment (F4).
            if current.is_some() && (raw.starts_with(' ') || raw.starts_with('\t')) {
                continue;
            }
            let c = c.trim();
            if !c.starts_with("---") && !c.is_empty() {
                if current.is_some() {
                    flush(&mut current, &mut ops);
                }
                comment_buf.push(c.to_string());
            }
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut current, &mut ops);
            continue;
        }
        if !raw.starts_with(' ')
            && !raw.starts_with('\t')
            && let Some((lhs, rhs)) = raw.split_once("==")
        {
            let head = lhs.trim();
            let op_name = head.split('(').next().unwrap_or(head).trim();
            if !op_name.is_empty()
                && op_name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                flush(&mut current, &mut ops);
                let desc = comment_buf.join(" ");
                comment_buf.clear();
                let mut body_lines = Vec::new();
                let r = rhs.split("\\*").next().unwrap_or(rhs).trim();
                if !r.is_empty() {
                    body_lines.push(r.to_string());
                }
                current = Some((op_name.to_string(), desc, body_lines));
                continue;
            }
        }
        if let Some((_, _, ref mut body_lines)) = current {
            let code = raw.split("\\*").next().unwrap_or(raw).trim_end();
            if !code.trim().is_empty() {
                body_lines.push(code.to_string());
            }
        } else {
            comment_buf.clear();
        }
    }
    flush(&mut current, &mut ops);
    ops
}

fn extract_next_actions(next_body: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in next_body.lines() {
        let mut s = line.trim();
        while let Some(rest) = s.strip_prefix("\\/") {
            s = rest.trim();
        }
        if s.starts_with("\\E") || s.starts_with("EXISTS") {
            if let Some((_, after)) = s.split_once(':') {
                s = after.trim();
                while let Some(rest) = s.strip_prefix("\\/") {
                    s = rest.trim();
                }
            } else {
                continue;
            }
        }
        for part in s.split("\\/") {
            let tok = part.trim();
            let name = tok.split(['(', ' ', '\t']).next().unwrap_or("").trim();
            if !name.is_empty()
                && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !out.iter().any(|x| x == name)
            {
                out.push(name.to_string());
            }
        }
    }
    out
}

fn extract_quoted_strings(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            let mut val = String::new();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                val.push(c);
            }
            if !val.is_empty() && !out.contains(&val) {
                out.push(val);
            }
        }
    }
    out
}

fn extract_state_eq(body: &str, var: &str) -> Vec<String> {
    let mut out = Vec::new();
    let needle = format!("{var} = \"");
    let is_id = |c: char| c.is_ascii_alphanumeric() || c == '_';
    for line in body.lines() {
        let l = line.trim();
        for (idx, _) in l.match_indices(&needle) {
            if l[..idx].chars().next_back().is_some_and(is_id) {
                continue;
            }
            let rest = &l[idx + needle.len()..];
            if let Some(end) = rest.find('"') {
                let v = rest[..end].to_string();
                if !v.is_empty() && !out.contains(&v) {
                    out.push(v);
                }
            }
        }
    }
    out
}

fn extract_from_states(body: &str, all_states: &[String]) -> Vec<String> {
    let mut out = extract_state_eq(body, "state");
    for line in body.lines() {
        let l = line.trim();
        if let Some(idx) = l.find("state \\in {") {
            let rest = &l[idx + "state \\in {".len()..];
            if let Some(end) = rest.find('}') {
                for s in extract_quoted_strings(&rest[..end]) {
                    if !out.contains(&s) {
                        out.push(s);
                    }
                }
            }
        } else if let Some(idx) = l.find("state \\notin {") {
            let rest = &l[idx + "state \\notin {".len()..];
            if let Some(end) = rest.find('}') {
                let excluded = extract_quoted_strings(&rest[..end]);
                for s in all_states {
                    if !excluded.contains(s) && !out.contains(s) {
                        out.push(s.clone());
                    }
                }
            }
        }
    }
    out
}

fn normalize_formula(body: &str) -> String {
    body.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn sanitize_mermaid_id(label: &str, used: &mut std::collections::BTreeSet<String>) -> String {
    let mut base: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if base.is_empty() || base.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        base = format!("s_{base}");
    }
    let mut cand = base.clone();
    let mut n = 2usize;
    while !used.insert(cand.clone()) {
        cand = format!("{base}_{n}");
        n += 1;
    }
    cand
}

fn build_mermaid(states: &[String], init_state: Option<&str>, actions: &[ActionDoc]) -> String {
    let mut lines = vec!["stateDiagram-v2".to_string()];
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    let mut used = std::collections::BTreeSet::new();
    let mut all_labels: Vec<String> = states.to_vec();
    if let Some(init) = init_state
        && !all_labels.iter().any(|s| s == init)
    {
        all_labels.push(init.to_string());
    }
    for a in actions {
        for s in a.from_states.iter().chain(a.to_states.iter()) {
            if !all_labels.contains(s) {
                all_labels.push(s.clone());
            }
        }
    }
    for label in &all_labels {
        let id = sanitize_mermaid_id(label, &mut used);
        ids.insert(label.clone(), id);
    }
    for label in &all_labels {
        let id = &ids[label];
        if id != label {
            let escaped = label.replace('"', "\\\"");
            lines.push(format!("    state \"{escaped}\" as {id}"));
        }
    }
    if let Some(init) = init_state
        && let Some(id) = ids.get(init)
    {
        lines.push(format!("    [*] --> {id}"));
    }
    let mut edges: Vec<String> = Vec::new();
    for a in actions {
        if a.to_states.is_empty() {
            continue;
        }
        let froms: Vec<&str> = if a.from_states.is_empty() {
            vec!["*"]
        } else {
            a.from_states.iter().map(String::as_str).collect()
        };
        for f in froms {
            if f == "*" {
                continue;
            }
            let Some(fid) = ids.get(f) else { continue };
            for t in &a.to_states {
                let Some(tid) = ids.get(t) else { continue };
                let edge = format!("    {fid} --> {tid}: {}", a.name);
                if !edges.contains(&edge) {
                    edges.push(edge);
                }
            }
        }
    }
    if edges.is_empty() {
        for label in states {
            let id = &ids[label];
            if id == label {
                lines.push(format!("    state \"{label}\" as {id}"));
            }
        }
    } else {
        lines.extend(edges);
    }
    lines.join("\n")
}

#[allow(clippy::too_many_arguments)]
fn build_explain_markdown(
    name: &str,
    tla_path: &str,
    summary: &str,
    constants: &[String],
    variables: &[String],
    invariants: &[InvariantDoc],
    properties: &[InvariantDoc],
    actions: &[ActionDoc],
    mermaid: &str,
) -> String {
    use std::fmt::Write as _;
    let mut md = format!("# Protocol Specification: {name}\n\nSource: `{tla_path}`\n");
    if !summary.is_empty() {
        let _ = write!(md, "\n{summary}\n");
    }
    if !constants.is_empty() || !variables.is_empty() {
        md.push_str("\n## Model\n");
        if !constants.is_empty() {
            let _ = writeln!(md, "- **Constants:** {}", constants.join(", "));
        }
        if !variables.is_empty() {
            let _ = writeln!(md, "- **Variables:** {}", variables.join(", "));
        }
    }
    if !invariants.is_empty() {
        md.push_str("\n## Safety Invariants (must hold in every reachable state)\n");
        for inv in invariants {
            if inv.description.is_empty() {
                let _ = writeln!(md, "- **{}**: `{}`", inv.name, inv.formula);
            } else {
                let _ = writeln!(
                    md,
                    "- **{}** — {} (`{}`)",
                    inv.name, inv.description, inv.formula
                );
            }
        }
    }
    if !properties.is_empty() {
        md.push_str("\n## Liveness Properties (must eventually hold)\n");
        for prop in properties {
            if prop.description.is_empty() {
                let _ = writeln!(md, "- **{}**: `{}`", prop.name, prop.formula);
            } else {
                let _ = writeln!(
                    md,
                    "- **{}** — {} (`{}`)",
                    prop.name, prop.description, prop.formula
                );
            }
        }
    }
    if !actions.is_empty() {
        md.push_str("\n## Actions\n");
        for a in actions {
            if a.description.is_empty() {
                let _ = writeln!(md, "- **{}**", a.name);
            } else {
                let _ = writeln!(md, "- **{}** — {}", a.name, a.description);
            }
        }
    }
    let _ = write!(md, "\n## State Machine\n\n```mermaid\n{mermaid}\n```\n");
    md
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

    #[test]
    fn explains_hallmark_loop_with_plain_english_invariants_and_mermaid() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let ex = explain_one(
            &root.join("specs/HallmarkLoop.tla"),
            &root.join("specs/HallmarkLoop.cfg"),
        )
        .expect("explain HallmarkLoop");
        assert_eq!(ex.name, "HallmarkLoop");
        assert!(ex.summary.contains("Hallmark's item lifecycle"));
        assert!(ex.constants.contains(&"Workers".to_string()));
        assert!(ex.variables.contains(&"state".to_string()));
        let no_double = ex
            .invariants
            .iter()
            .find(|i| i.name == "NoDoubleShip")
            .expect("NoDoubleShip invariant");
        assert!(
            no_double
                .description
                .contains("Never ship the same item twice"),
            "{:?}",
            no_double
        );
        assert!(no_double.formula.contains("shippedCount <= 1"));
        assert!(
            ex.properties
                .iter()
                .any(|p| p.name == "EventuallyTerminates")
        );
        assert!(ex.mermaid.starts_with("stateDiagram-v2\n"));
        assert!(ex.mermaid.contains("[*] --> Development"), "{}", ex.mermaid);
        assert!(
            ex.mermaid.contains("Development --> Checks: Ready"),
            "{}",
            ex.mermaid
        );
        assert!(
            ex.mermaid.contains("Hallmarked --> Closed: FinishShip"),
            "{}",
            ex.mermaid
        );
        assert!(ex.markdown.contains("```mermaid\nstateDiagram-v2"));
    }

    #[test]
    fn contains_ident_matches_whole_identifiers_only() {
        assert!(contains_ident(
            "assert_eq!(NoDoubleShip, true);",
            "NoDoubleShip"
        ));
        assert!(contains_ident("// NoDoubleShip", "NoDoubleShip"));
        assert!(!contains_ident("NoDoubleShipExtra", "NoDoubleShip"));
        assert!(!contains_ident("MyNoDoubleShip", "NoDoubleShip"));
    }

    #[test]
    fn explain_preserves_multiline_operators_with_internal_comments_and_sanitizes_mermaid() {
        let tla = r#"---- MODULE Payout ----
VARIABLE state, prev_state
States == {"awaiting review", "in-progress", "done"}
Init == state = "awaiting review" /\ prev_state = "none"
\* Start processing an order.
Start ==
    /\ state = "awaiting review"
    \* ensure previous state does not confuse parser
    /\ prev_state = "none"
    /\ state' = "in-progress"
    /\ prev_state' = "awaiting review"
Finish ==
    /\ (state = "in-progress" \/ state = "awaiting review")
    /\ state' = "done"
    /\ UNCHANGED prev_state
Next ==
    \/ Start
    \* another branch
    \/ Finish
\* Must never skip validation.
ValidState == state \in States
====
"#;
        let cfg = "INIT Init\nNEXT Next\nINVARIANT ValidState\n";
        let ex = explain_str("Payout", "specs/Payout.tla", "specs/Payout.cfg", tla, cfg);
        assert_eq!(ex.actions.len(), 2, "{:?}", ex.actions);
        assert_eq!(ex.actions[0].name, "Start");
        assert_eq!(ex.actions[0].from_states, vec!["awaiting review"]);
        assert_eq!(ex.actions[0].to_states, vec!["in-progress"]);
        assert_eq!(ex.actions[1].name, "Finish");
        assert_eq!(
            ex.actions[1].from_states,
            vec!["awaiting review", "in-progress"]
        );
        assert!(
            ex.mermaid
                .contains("state \"awaiting review\" as awaiting_review"),
            "{}",
            ex.mermaid
        );
        assert!(
            ex.mermaid.contains("state \"in-progress\" as in_progress"),
            "{}",
            ex.mermaid
        );
        assert!(
            ex.mermaid.contains("[*] --> awaiting_review"),
            "{}",
            ex.mermaid
        );
        assert!(
            ex.mermaid
                .contains("awaiting_review --> in_progress: Start"),
            "{}",
            ex.mermaid
        );
        assert!(
            ex.mermaid.contains("in_progress --> done: Finish"),
            "{}",
            ex.mermaid
        );
    }
}

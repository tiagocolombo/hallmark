//! `hall spec`: built-in zero-JVM TLA+ model checking and JSONL trace
//! conformance (ADR 0097).

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::{SpecAction, SpecArgs};
use crate::config::Config;
use crate::error::{ErrorCode, HallError, Result};
use crate::output::{Out, Render, Response};
use crate::repo::Repo;
use crate::spec::{self, CheckOpts, CheckResult, ConformResult, Discovered, NegResult};

#[derive(Debug, Serialize, JsonSchema)]
pub struct SpecListOut {
    pub dir: String,
    pub runner: String,
    #[serde(flatten)]
    pub discovered: Discovered,
}

impl Render for SpecListOut {
    fn render(&self) -> String {
        if self.discovered.specs.is_empty() {
            return format!(
                "No TLA+ specs with a .cfg found in {} (runner: {}).\n",
                self.dir, self.runner
            );
        }
        let mut s = format!(
            "{} TLA+ spec{} in {} (runner: {}):\n",
            self.discovered.specs.len(),
            if self.discovered.specs.len() == 1 {
                ""
            } else {
                "s"
            },
            self.dir,
            self.runner
        );
        for e in &self.discovered.specs {
            s.push_str(&format!("  {}  ({})\n", e.name, e.tla));
            if !e.invariants.is_empty() {
                s.push_str(&format!("    invariants: {}\n", e.invariants.join(", ")));
            }
            if !e.properties.is_empty() {
                s.push_str(&format!("    properties: {}\n", e.properties.join(", ")));
            }
            if !e.neg_cfgs.is_empty() {
                s.push_str(&format!("    mutations:  {}\n", e.neg_cfgs.len()));
            }
            if !e.traces.is_empty() {
                s.push_str(&format!("    traces:     {}\n", e.traces.len()));
            }
        }
        s
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SpecCheckOut {
    pub passed: bool,
    pub runner: String,
    pub checks: Vec<CheckResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mutations: Vec<NegResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub traces: Vec<ConformResult>,
}

impl Render for SpecCheckOut {
    fn render(&self) -> String {
        let mut s = String::new();
        for c in &self.checks {
            let mark = if c.passed { "✓" } else { "✗" };
            s.push_str(&format!(
                "{mark} {} ({}) · {} states ({} distinct, depth {}) in {}ms\n",
                c.name, c.status, c.generated, c.distinct, c.depth, c.duration_ms
            ));
            if let Some(v) = &c.violated {
                s.push_str(&format!("  violated: {v}\n"));
            }
            if let Some(m) = &c.message {
                s.push_str(&format!("  {m}\n"));
            }
            if !c.dead_actions.is_empty() {
                s.push_str(&format!("  dead actions: {}\n", c.dead_actions.join(", ")));
            }
            for step in &c.trace {
                let act = step.action.as_deref().unwrap_or("Init");
                let vars: Vec<String> = step
                    .changes
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect();
                s.push_str(&format!("  {}. {act}: {}\n", step.step, vars.join(", ")));
            }
        }
        for n in &self.mutations {
            let mark = if n.passed { "✓" } else { "✗" };
            let detail = n
                .caught
                .as_deref()
                .map(|c| format!("caught {c}"))
                .or_else(|| n.message.clone())
                .unwrap_or_else(|| n.status.clone());
            s.push_str(&format!(
                "{mark} mutation {} · {detail} ({}ms)\n",
                n.name, n.duration_ms
            ));
        }
        for t in &self.traces {
            let mark = if t.passed { "✓" } else { "✗" };
            s.push_str(&format!(
                "{mark} trace {} ({}) · {}/{} observations ({}ms)\n",
                t.trace, t.status, t.matched, t.observations, t.duration_ms
            ));
            if let Some(m) = &t.message {
                if let Some(l) = t.line {
                    s.push_str(&format!("  line {l}: {m}\n"));
                } else {
                    s.push_str(&format!("  {m}\n"));
                }
            }
        }
        if self.checks.is_empty() && self.mutations.is_empty() && self.traces.is_empty() {
            s.push_str("No TLA+ specs found.\n");
        }
        s
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SpecConformOut {
    #[serde(flatten)]
    pub result: ConformResult,
}

impl Render for SpecConformOut {
    fn render(&self) -> String {
        let mark = if self.result.passed { "✓" } else { "✗" };
        let mut s = format!(
            "{mark} {} against {} ({}) · {}/{} observations ({}ms)\n",
            self.result.trace,
            self.result.tla,
            self.result.status,
            self.result.matched,
            self.result.observations,
            self.result.duration_ms
        );
        if let Some(m) = &self.result.message {
            if let Some(l) = self.result.line {
                s.push_str(&format!("  line {l}: {m}\n"));
            } else {
                s.push_str(&format!("  {m}\n"));
            }
        }
        s
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SpecVerifyNegOut {
    #[serde(flatten)]
    pub result: NegResult,
}

impl Render for SpecVerifyNegOut {
    fn render(&self) -> String {
        let mark = if self.result.passed { "✓" } else { "✗" };
        let detail = self
            .result
            .caught
            .as_deref()
            .map(|c| format!("caught {c}"))
            .or_else(|| self.result.message.clone())
            .unwrap_or_else(|| self.result.status.clone());
        format!(
            "{mark} mutation {} ({}) · {detail} ({}ms)\n",
            self.result.name, self.result.cfg, self.result.duration_ms
        )
    }
}

#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
#[allow(dead_code, clippy::large_enum_variant)]
pub enum SpecReply {
    List(Out<SpecListOut>),
    Check(Out<SpecCheckOut>),
    Conform(Out<SpecConformOut>),
    VerifyNeg(Out<SpecVerifyNegOut>),
}

pub fn run(cwd: &Path, a: SpecArgs) -> Result<Response> {
    match a.action {
        SpecAction::Exec { args } => spec::exec_embedded(&args),
        SpecAction::List { path } => list(cwd, path.as_deref()),
        SpecAction::Check {
            path,
            config,
            no_coverage,
            no_mutations,
            no_traces,
            max_memory,
            workers,
            hidden,
        } => check(
            cwd,
            path.as_deref(),
            config.as_deref(),
            no_coverage,
            no_mutations,
            no_traces,
            max_memory.as_deref(),
            workers.as_deref(),
            hidden,
        ),
        SpecAction::Conform {
            spec_file,
            trace,
            config,
            hidden,
            stutter,
        } => conform(cwd, &spec_file, &trace, config.as_deref(), hidden, stutter),
        SpecAction::VerifyNeg {
            spec_file,
            config,
            max_memory,
        } => verify_neg(cwd, &spec_file, &config, max_memory.as_deref()),
    }
}

fn repo_config(cwd: &Path) -> Result<(PathBuf, Config)> {
    match Repo::discover(cwd) {
        Ok(r) => Ok((r.toplevel.clone(), r.config)),
        Err(e) if e.code == ErrorCode::NotARepo => Ok((cwd.to_path_buf(), Config::default())),
        Err(e) => Err(e),
    }
}

fn list(cwd: &Path, path: Option<&Path>) -> Result<Response> {
    let (root, cfg) = repo_config(cwd)?;
    let specs_dir = match path {
        Some(p) => resolve(cwd, p),
        None => root.join(&cfg.specs.dir),
    };
    let traces_dir = root.join(&cfg.specs.traces);
    let discovered = spec::discover(&specs_dir, &traces_dir);
    let has_specs = !discovered.specs.is_empty();
    let out = SpecListOut {
        dir: crate::paths::display(&specs_dir),
        runner: cfg.specs.runner.as_str().to_string(),
        discovered,
    };
    let next = if has_specs {
        vec!["hall spec check".into()]
    } else {
        vec!["hall schema config".into()]
    };
    Ok(Response::new(out, next))
}

#[allow(clippy::too_many_arguments)]
fn check(
    cwd: &Path,
    path: Option<&Path>,
    explicit_cfg: Option<&Path>,
    no_coverage: bool,
    no_mutations: bool,
    no_traces: bool,
    max_memory: Option<&str>,
    workers: Option<&str>,
    hidden: u32,
) -> Result<Response> {
    let (root, cfg) = repo_config(cwd)?;
    let opts = CheckOpts {
        runner: cfg.specs.runner,
        max_memory: max_memory
            .map(String::from)
            .unwrap_or_else(|| cfg.specs.max_memory.clone()),
        workers: workers.unwrap_or("auto").to_string(),
        check_coverage: !no_coverage && cfg.specs.check_coverage,
    };

    let mut checks = Vec::new();
    let mut mutations = Vec::new();
    let mut traces = Vec::new();

    if let Some(p) = path {
        let resolved = resolve(cwd, p);
        if resolved.is_file() {
            let cfg_path = match explicit_cfg {
                Some(c) => resolve(cwd, c),
                None => resolved.with_extension("cfg"),
            };
            if !cfg_path.is_file() {
                return Err(HallError::usage(format!(
                    "no config file found at {}; pass --config <file>",
                    crate::paths::display(&cfg_path)
                ))
                .next(["hall spec list"]));
            }
            checks.push(spec::check_one(&resolved, &cfg_path, &opts, cwd)?);
            if (!no_mutations || !no_traces) && explicit_cfg.is_none() {
                let parent = resolved.parent().unwrap_or(cwd);
                let disc = spec::discover(parent, &root.join(&cfg.specs.traces));
                if let Some(entry) = disc
                    .specs
                    .iter()
                    .find(|e| Path::new(&e.tla) == resolved.as_path())
                {
                    if !no_mutations {
                        for neg in &entry.neg_cfgs {
                            mutations.push(spec::verify_neg_one(
                                &resolved,
                                Path::new(neg),
                                &opts,
                                cwd,
                            )?);
                        }
                    }
                    if !no_traces {
                        for tr in &entry.traces {
                            traces.push(spec::conform_one(
                                &resolved,
                                &cfg_path,
                                Path::new(tr),
                                hidden,
                                false,
                                cwd,
                            )?);
                        }
                    }
                }
            }
        } else if resolved.is_dir() {
            let disc = spec::discover(&resolved, &root.join(&cfg.specs.traces));
            run_discovered(
                &disc,
                &opts,
                no_mutations,
                no_traces,
                hidden,
                cwd,
                &mut checks,
                &mut mutations,
                &mut traces,
            )?;
        } else {
            return Err(HallError::usage(format!(
                "spec path not found: {}",
                crate::paths::display(&resolved)
            ))
            .next(["hall spec list"]));
        }
    } else {
        let specs_dir = root.join(&cfg.specs.dir);
        let traces_dir = root.join(&cfg.specs.traces);
        let disc = spec::discover(&specs_dir, &traces_dir);
        run_discovered(
            &disc,
            &opts,
            no_mutations,
            no_traces,
            hidden,
            cwd,
            &mut checks,
            &mut mutations,
            &mut traces,
        )?;
    }

    let passed = checks.iter().all(|c| c.passed)
        && mutations.iter().all(|m| m.passed)
        && traces.iter().all(|t| t.passed);

    let out = SpecCheckOut {
        passed,
        runner: opts.runner.as_str().to_string(),
        checks,
        mutations,
        traces,
    };
    let next = if passed {
        vec!["hall spec list".into()]
    } else {
        vec!["hall spec check".into(), "hall spec list".into()]
    };
    let mut resp = Response::new(out, next);
    if !passed {
        resp.exit = ErrorCode::ChecksFailed.exit_code();
    }
    Ok(resp)
}

#[allow(clippy::too_many_arguments)]
fn run_discovered(
    disc: &Discovered,
    opts: &CheckOpts,
    no_mutations: bool,
    no_traces: bool,
    hidden: u32,
    cwd: &Path,
    checks: &mut Vec<CheckResult>,
    mutations: &mut Vec<NegResult>,
    traces: &mut Vec<ConformResult>,
) -> Result<()> {
    for entry in &disc.specs {
        let tla = Path::new(&entry.tla);
        let cfg = Path::new(&entry.cfg);
        checks.push(spec::check_one(tla, cfg, opts, cwd)?);
        if !no_mutations {
            for neg in &entry.neg_cfgs {
                mutations.push(spec::verify_neg_one(tla, Path::new(neg), opts, cwd)?);
            }
        }
        if !no_traces {
            for tr in &entry.traces {
                traces.push(spec::conform_one(
                    tla,
                    cfg,
                    Path::new(tr),
                    hidden,
                    false,
                    cwd,
                )?);
            }
        }
    }
    Ok(())
}

fn conform(
    cwd: &Path,
    spec_file: &Path,
    trace: &Path,
    explicit_cfg: Option<&Path>,
    hidden: u32,
    stutter: bool,
) -> Result<Response> {
    let tla = resolve(cwd, spec_file);
    let trace_path = resolve(cwd, trace);
    let cfg = match explicit_cfg {
        Some(c) => resolve(cwd, c),
        None => tla.with_extension("cfg"),
    };
    if !tla.is_file() {
        return Err(HallError::usage(format!(
            "spec file not found: {}",
            crate::paths::display(&tla)
        )));
    }
    if !cfg.is_file() {
        return Err(HallError::usage(format!(
            "config file not found: {}; pass --config <file>",
            crate::paths::display(&cfg)
        )));
    }
    if !trace_path.is_file() {
        return Err(HallError::usage(format!(
            "trace file not found: {}",
            crate::paths::display(&trace_path)
        )));
    }
    let result = spec::conform_one(&tla, &cfg, &trace_path, hidden, stutter, cwd)?;
    let passed = result.passed;
    let out = SpecConformOut { result };
    let mut resp = Response::new(out, vec!["hall spec check".into()]);
    if !passed {
        resp.exit = ErrorCode::ChecksFailed.exit_code();
    }
    Ok(resp)
}

fn verify_neg(
    cwd: &Path,
    spec_file: &Path,
    neg_cfg: &Path,
    max_memory: Option<&str>,
) -> Result<Response> {
    let (_, cfg) = repo_config(cwd)?;
    let tla = resolve(cwd, spec_file);
    let neg = resolve(cwd, neg_cfg);
    if !tla.is_file() {
        return Err(HallError::usage(format!(
            "spec file not found: {}",
            crate::paths::display(&tla)
        )));
    }
    if !neg.is_file() {
        return Err(HallError::usage(format!(
            "negative config not found: {}",
            crate::paths::display(&neg)
        )));
    }
    let opts = CheckOpts {
        runner: cfg.specs.runner,
        max_memory: max_memory
            .map(String::from)
            .unwrap_or_else(|| cfg.specs.max_memory.clone()),
        ..CheckOpts::default()
    };
    let result = spec::verify_neg_one(&tla, &neg, &opts, cwd)?;
    let passed = result.passed;
    let out = SpecVerifyNegOut { result };
    let mut resp = Response::new(out, vec!["hall spec check".into()]);
    if !passed {
        resp.exit = ErrorCode::ChecksFailed.exit_code();
    }
    Ok(resp)
}

fn resolve(cwd: &Path, p: &Path) -> PathBuf {
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        cwd.join(p)
    }
}

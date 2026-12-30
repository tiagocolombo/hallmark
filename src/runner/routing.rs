//! Engine limits and per-engine failure backoffs are shared by roles in a
//! repository. This cache is advisory: losing it only means trying the
//! preferred engine again.
use super::*;

/// Bounded per-engine backoff durations (seconds) for consecutive engine,
/// harness, sandbox, or permission failures: 5m, 15m, 30m, capped at 60m.
pub(crate) const ENGINE_BACKOFF_SECS: [i64; 4] = [300, 900, 1800, 3600];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Target {
    engine: String,
    model: String,
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.engine, self.model)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct EngineBackoff {
    failures: u32,
    until: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

impl Default for EngineBackoff {
    fn default() -> Self {
        Self {
            failures: 0,
            until: Timestamp::UNIX_EPOCH,
            reason: None,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    limits: BTreeMap<String, Timestamp>,
    #[serde(default)]
    backoffs: BTreeMap<String, EngineBackoff>,
    last: BTreeMap<String, Target>,
    #[serde(default)]
    exhausted: std::collections::BTreeSet<String>,
    /// Roles whose `last` fallback ran because the primary couldn't run.
    #[serde(default)]
    broken: std::collections::BTreeSet<String>,
    /// The `hall` version that last wrote this state; an upgrade clears stale
    /// harness/sandbox backoffs while preserving provider rate limits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    version: Option<String>,
}

fn engine_backoff_secs(failures: u32) -> i64 {
    let idx = (failures.saturating_sub(1) as usize).min(ENGINE_BACKOFF_SECS.len() - 1);
    ENGINE_BACKOFF_SECS[idx]
}

fn normalize_state(state: &mut State, now: Timestamp) {
    state.limits.retain(|_, until| *until > now);
    let cur = crate::recovery::hall_version();
    if state
        .version
        .as_deref()
        .is_some_and(|v| crate::recovery::is_newer_version(cur, v))
    {
        state.backoffs.clear();
    }
}

fn cooling_until(state: &State, engine: &str, now: Timestamp) -> Option<Timestamp> {
    let limit = state.limits.get(engine).copied().filter(|u| *u > now);
    let backoff = state
        .backoffs
        .get(engine)
        .map(|b| b.until)
        .filter(|u| *u > now);
    match (limit, backoff) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

fn read_state_at(hall: &crate::journal::Hall, now: Timestamp) -> State {
    let path = hall.root.join("engine-limits.json");
    let bytes = std::fs::read(&path).unwrap_or_default();
    let mut state: State = serde_json::from_slice(&bytes).unwrap_or_default();
    normalize_state(&mut state, now);
    state
}

#[cfg(test)]
fn read_state(hall: &crate::journal::Hall) -> State {
    read_state_at(hall, crate::worker::now())
}

fn update<T>(hall: &crate::journal::Hall, f: impl FnOnce(&mut State) -> T) -> Option<T> {
    let path = hall.root.join("engine-limits.json");
    hall.with_repo_lock(|| {
        let now = crate::worker::now();
        let bytes = std::fs::read(&path).unwrap_or_default();
        let mut state: State = serde_json::from_slice(&bytes).unwrap_or_default();
        normalize_state(&mut state, now);
        let result = f(&mut state);
        let non_empty = !state.limits.is_empty()
            || !state.backoffs.is_empty()
            || !state.last.is_empty()
            || !state.exhausted.is_empty();
        if non_empty || !bytes.is_empty() {
            state.version = Some(crate::recovery::hall_version().to_string());
            let new = serde_json::to_vec(&state)?;
            if new != bytes {
                std::fs::write(path, new)?;
            }
        }
        Ok(result)
    })
    .map_err(|e| hall.live(&format!("engine limit cache: {e}")))
    .ok()
}

pub(crate) fn retry_all(hall: &crate::journal::Hall) {
    update(hall, |s| {
        s.limits.clear();
        s.backoffs.clear();
    });
}

/// Configured fallback engines for `role` (distinct from the primary) that are
/// neither rate-limited nor in per-engine backoff at `now`. Spends no tokens
/// and spawns no CLI.
pub(crate) fn available_fallbacks(
    repo: &Repo,
    role: crate::config::Role,
    now: Timestamp,
) -> Vec<String> {
    let resolved = crate::engine::resolve_role(&repo.config, role);
    let chain = targets_for(
        &repo.config,
        &resolved.engine,
        &resolved.model,
        &resolved.fallbacks,
        resolved.fallback_model.as_deref(),
    );
    let primary = &chain[0].engine;
    let state = read_state_at(&repo.hall, now);
    let mut out = Vec::new();
    for t in &chain[1..] {
        if &t.engine != primary
            && cooling_until(&state, &t.engine, now).is_none()
            && !out.contains(&t.engine)
        {
            out.push(t.engine.clone());
        }
    }
    out
}

/// Whether every engine in `chain` is out of service for now, at least one of
/// them only after a failure of its own.
fn rest(state: &State, chain: &[Target], now: Timestamp) -> Option<super::Rest> {
    let until = chain
        .iter()
        .map(|t| cooling_until(state, &t.engine, now))
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .min()?;
    let limited = |engine: &str| state.limits.get(engine).is_some_and(|u| *u > now);
    let resting = chain.iter().find(|t| !limited(&t.engine))?;
    Some(super::Rest {
        until,
        reason: why_resting(&state.backoffs, &resting.engine),
    })
}

fn why_resting(backoffs: &BTreeMap<String, EngineBackoff>, engine: &str) -> String {
    match backoffs.get(engine).and_then(|b| b.reason.as_deref()) {
        Some(why) => format!("{engine} failed ({why})"),
        None => format!("{engine} failed"),
    }
}

pub(super) fn resting(repo: &Repo, role: crate::config::Role) -> Option<super::Rest> {
    let r = crate::engine::resolve_role(&repo.config, role);
    let chain = targets_for(
        &repo.config,
        &r.engine,
        &r.model,
        &r.fallbacks,
        r.fallback_model.as_deref(),
    );
    let now = crate::worker::now();
    rest(&read_state_at(&repo.hall, now), &chain, now)
}

pub(super) fn resting_for(repo: &Repo, req: &RunRequest) -> Option<super::Rest> {
    let now = crate::worker::now();
    rest(&read_state_at(&repo.hall, now), &targets(repo, req), now)
}

#[derive(Default)]
pub(crate) struct EngineStatus {
    /// The end of a plan limit.
    pub until: Option<Timestamp>,
    /// The end of a rest after the engine's own failure, and the failure.
    pub backoff: Option<(Timestamp, String)>,
    pub exhausted_roles: Vec<&'static str>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum EngineProbe {
    Cli(String),
    Api(String),
}

fn is_cli(name: &str, config: &crate::config::Config) -> bool {
    crate::engine::BUILTIN_CLI_ENGINES.contains(&name)
        || config
            .engines
            .custom
            .keys()
            .any(|k| k.eq_ignore_ascii_case(name))
}

impl EngineProbe {
    pub fn label(&self, config: &crate::config::Config) -> String {
        match self {
            Self::Api(name) if is_cli(name, config) => format!("api:{name}"),
            Self::Api(name) | Self::Cli(name) => name.clone(),
        }
    }
}

/// Doctor reads one snapshot, including fallbacks that aren't active yet.
pub(crate) fn configured_engines(repo: Option<&Repo>) -> BTreeMap<EngineProbe, EngineStatus> {
    use crate::config::Role;
    use EngineProbe::{Api, Cli};
    let mut engines = BTreeMap::from([(Cli("claude".into()), EngineStatus::default())]);
    let Some(repo) = repo else {
        return engines;
    };
    let config = &repo.config;
    let now = crate::worker::now();
    let state = read_state_at(&repo.hall, now);
    for name in config.engines.custom.keys() {
        engines.entry(Cli(name.to_ascii_lowercase())).or_default();
    }
    for name in config.engines.providers.keys() {
        engines.entry(Api(name.to_ascii_lowercase())).or_default();
    }
    for role in [
        Role::Intake,
        Role::Builder,
        Role::Reviewer,
        Role::Fixer,
        Role::Librarian,
    ] {
        let r = crate::engine::resolve_role(config, role);
        let chain = targets_for(
            config,
            &r.engine,
            &r.model,
            &r.fallbacks,
            r.fallback_model.as_deref(),
        );
        // The record stays until the role next succeeds; it holds only while
        // every engine in the chain is still out, as in `role_states`.
        let exhausted = state.exhausted.contains(role.as_str())
            && chain
                .iter()
                .all(|t| cooling_until(&state, &t.engine, now).is_some());
        for target in chain {
            let probe = if is_cli(&target.engine, config) {
                Cli(target.engine.clone())
            } else if target.engine == "api" {
                Api(crate::engine::api::provider_name(&target.model, config))
            } else {
                Api(target.engine.clone())
            };
            let status = engines.entry(probe).or_default();
            status.until = status.until.max(state.limits.get(&target.engine).copied());
            if exhausted && !status.exhausted_roles.contains(&role.as_str()) {
                status.exhausted_roles.push(role.as_str());
            }
        }
    }
    for (probe, status) in &mut engines {
        status.until = status
            .until
            .max(state.limits.get(&probe.label(config)).copied());
        // An API provider's rest is kept under the name its role gives it. A
        // CLI of the same name keeps its own there.
        let names: &[&str] = match probe {
            Cli(name) => &[name],
            Api(name) if is_cli(name, config) => &["api"],
            Api(name) => &[name, "api"],
        };
        status.backoff = names.iter().find_map(|name| {
            let b = state.backoffs.get(*name).filter(|b| b.until > now)?;
            Some((b.until, b.reason.clone().unwrap_or_default()))
        });
    }
    engines
}

/// Active routing state for one role, computed from config and live rate limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoleState {
    pub role: crate::config::Role,
    pub engine: String,
    pub model: String,
    pub primary: Option<String>,
    /// `primary`, `fallback`, or `exhausted`.
    pub status: &'static str,
    pub until: Option<Timestamp>,
}

/// Returns the active engine and model for every role in Floor order,
/// reflecting any live rate-limit fallbacks from `engine-limits.json`.
pub(crate) fn role_states(repo: &Repo) -> Vec<RoleState> {
    use crate::config::Role;
    let now = crate::worker::now();
    let state = read_state_at(&repo.hall, now);
    [
        Role::Intake,
        Role::Builder,
        Role::Reviewer,
        Role::Fixer,
        Role::Librarian,
    ]
    .into_iter()
    .map(|role| {
        let resolved = crate::engine::resolve_role(&repo.config, role);
        let chain = targets_for(
            &repo.config,
            &resolved.engine,
            &resolved.model,
            &resolved.fallbacks,
            resolved.fallback_model.as_deref(),
        );
        let primary = &chain[0];
        let is_cooling = |eng: &str| cooling_until(&state, eng, now).is_some();
        // A primary that can't run has no limit to show: go by the last run.
        let stand_in = (!is_cooling(&primary.engine) && state.broken.contains(role.as_str()))
            .then(|| state.last.get(role.as_str()))
            .flatten()
            .filter(|t| chain.contains(t) && !is_cooling(&t.engine));
        if let Some(active) = stand_in.or_else(|| chain.iter().find(|t| !is_cooling(&t.engine))) {
            let is_fallback = active != primary;
            RoleState {
                role,
                engine: active.engine.clone(),
                model: active.model.clone(),
                primary: is_fallback.then(|| primary.to_string()),
                status: if is_fallback { "fallback" } else { "primary" },
                until: is_fallback
                    .then(|| cooling_until(&state, &primary.engine, now))
                    .flatten(),
            }
        } else {
            let until = chain
                .iter()
                .filter_map(|t| cooling_until(&state, &t.engine, now))
                .min();
            RoleState {
                role,
                engine: primary.engine.clone(),
                model: primary.model.clone(),
                primary: None,
                status: "exhausted",
                until,
            }
        }
    })
    .collect()
}

fn announce(repo: &Repo, message: String) {
    repo.hall.live(&message);
    crate::notify::fallback(repo, &message);
}

fn targets_for(
    config: &crate::config::Config,
    primary_engine: &str,
    primary_model: &str,
    fallbacks: &[String],
    fallback_model: Option<&str>,
) -> Vec<Target> {
    let mut chain = vec![Target {
        engine: primary_engine.into(),
        model: primary_model.into(),
    }];
    for spec in fallbacks.iter().map(String::as_str).chain(fallback_model) {
        let (engine, model) = crate::engine::parse_model_spec(spec, config);
        let target = Target {
            engine: engine.unwrap_or_else(|| primary_engine.into()),
            model,
        };
        if !chain.contains(&target) {
            chain.push(target);
        }
    }
    chain
}

fn targets(repo: &Repo, req: &RunRequest) -> Vec<Target> {
    let primary = req.engine.as_deref().unwrap_or("claude");
    let mut chain = targets_for(
        &repo.config,
        primary,
        req.model.as_deref().unwrap_or_default(),
        &req.fallbacks,
        req.fallback_model.as_deref(),
    );
    if req.claude_only {
        chain.retain(|target| target.engine == "claude");
    }
    chain
}

/// Launch, sandbox, and permission errors from an engine adapter mean the
/// candidate engine itself could not execute reliably, so it is placed on
/// per-engine backoff and failover moves to the next configured engine
/// (ADR 0113). Arbitrary non-adapter errors (such as `Writer::finish`
/// returning `complete: false` with a summary mentioning "harness" or
/// "permission denied") are never classified as engine errors.
pub(crate) fn is_engine_error(message: &str) -> bool {
    if message.starts_with("could not run ")
        || message.starts_with("could not wait for ")
        || message.starts_with("unreadable ")
        || message.starts_with("could not prepare ")
        || message.starts_with(PERMISSION_DENIED)
        || message.starts_with(GATE_BLOCKED)
        || message.starts_with("sandbox error:")
        || message.starts_with("sandbox unavailable")
        || (message.starts_with("custom engine ")
            && (message.contains("sandbox = false") || message.contains("empty `command`")))
    {
        return true;
    }
    let is_cli_adapter_failure = message.starts_with("claude -p failed")
        || message.starts_with("agy -p failed:")
        || message.starts_with("codex exec failed:")
        || message.starts_with("gemini failed:")
        || message.starts_with("opencode failed:")
        || (message.starts_with("custom:") && message.contains(" failed:"));
    if !is_cli_adapter_failure {
        return false;
    }
    let lower = message.to_ascii_lowercase();
    lower.contains("permission denied")
        || lower.contains("harness initialization failed")
        || lower.contains("harness failed")
        || lower.contains("harness error")
        || lower.contains("operation not permitted")
        || lower.contains("approval required")
        || (lower.contains("headless mode") && lower.contains("denied"))
        || (lower.contains("sandbox")
            && (lower.contains("unavailable")
                || lower.contains("failed")
                || lower.contains("blocked")
                || lower.contains("refused")
                || lower.contains("denied")
                || lower.contains("doesn't run")))
}

/// The outcome when no engine ran.
fn not_started() -> RunOutcome {
    RunOutcome {
        result: None,
        raw: String::new(),
        stderr: String::new(),
        exit_code: None,
        duration_ms: 0,
        failure: Some(Failure::RateLimited { until: None }),
        left_running: None,
    }
}

/// Runs `req` on the first engine of its chain that can.
///
/// An engine that fails leaves its edits where they are, and the next one goes
/// on from them (ADR 0113). They are never undone: a person or an editor may
/// have written to the same worktree meanwhile.
pub(super) fn run(
    repo: &Repo,
    item: Option<ItemId>,
    req: &RunRequest,
    mut attempt: impl FnMut(&RunRequest) -> Result<RunOutcome>,
) -> Result<RunOutcome> {
    let chain = targets(repo, req);
    let primary = &chain[0];
    let who = format!("{} {}", label(item), req.role);
    let now = crate::worker::now();
    let (mut limits, mut backoffs, last) = update(&repo.hall, |s| {
        (
            s.limits.clone(),
            s.backoffs.clone(),
            s.last.get(&req.role).cloned(),
        )
    })
    .unwrap_or_default();
    let initial = limits.clone();
    let mut previous = last.as_ref().unwrap_or(primary);
    let mut last_error: Option<String> = None;
    let mut primary_failed = false;
    let mut skipped_cooling = false;
    let mut outcome: Option<RunOutcome> = None;
    // A writer whose completed edits only lacked their gate check (ADR 0103):
    // edits are handed to the next engine; if none is left, the refusal says
    // more than a later engine's failure does.
    let mut blocked: Option<RunOutcome> = None;
    let is_cooling = |engine: &str,
                      limits: &BTreeMap<String, Timestamp>,
                      backoffs: &BTreeMap<String, EngineBackoff>,
                      at: Timestamp| {
        limits.get(engine).is_some_and(|u| *u > at)
            || backoffs.get(engine).is_some_and(|b| b.until > at)
    };

    for (idx, target) in chain.iter().enumerate() {
        let now_step = crate::worker::now();
        // Other workers' runs may have found an engine out of service since.
        // What this run learned about an engine it tried stays.
        if idx > 0
            && let Some((l, b)) = update(&repo.hall, |s| (s.limits.clone(), s.backoffs.clone()))
        {
            let tried = |engine: &String| chain[..idx].iter().any(|t| t.engine == *engine);
            limits.retain(|e, _| tried(e));
            backoffs.retain(|e, _| tried(e));
            limits.extend(l);
            backoffs.extend(b);
        }
        if is_cooling(&target.engine, &limits, &backoffs, now_step) {
            // An engine that failed in this very run isn't one to wait for.
            skipped_cooling |= !chain[..idx].iter().any(|t| t.engine == target.engine);
            continue;
        }
        // An engine edits only under this run's own claim, which lasts longer
        // than the engine may take. Once the claim is over, the item is
        // someone else's: nothing starts, and the worktree is left as it is.
        if let Some(lease) = &req.lease
            && !lease.begin(&repo.hall, req.timeout_secs)?
        {
            let mut ended = outcome.take().unwrap_or_else(not_started);
            ended.failure = Some(Failure::TakenOver);
            return Ok(ended);
        }
        let mut next = req.clone();
        // A stand-in this role already runs on isn't a change.
        if target != primary && target != previous && last.as_ref() != Some(target) {
            let change = if previous.engine == target.engine {
                "Model changed"
            } else {
                "Engine changed"
            };
            let reason = match limits.get(&previous.engine).filter(|u| **u > now_step) {
                Some(until) => format!("rate-limited until {until}"),
                None => match backoffs
                    .get(&previous.engine)
                    .filter(|b| b.until > now_step)
                {
                    Some(b) => match &b.reason {
                        Some(r) => format!("{r} (backoff until {})", b.until),
                        None => format!("backing off until {}", b.until),
                    },
                    None => last_error
                        .as_deref()
                        .map(|e| crate::output::clip(e, 120))
                        .unwrap_or_else(|| "unavailable".into()),
                },
            };
            announce(
                repo,
                format!("{change}: {who} switched from {previous} to {target} ({reason})"),
            );
        }
        if target != primary {
            next.engine = (target.engine != "claude").then(|| target.engine.clone());
            next.model = Some(target.model.clone());
            next.fallback_model = None;
            next.fallbacks.clear();
        }
        let mut result = attempt(&next)?;

        match &mut result.failure {
            Some(Failure::RateLimited { until }) => {
                let now_err = crate::worker::now();
                let reset = until.filter(|u| *u > now_err).unwrap_or_else(|| {
                    now_err + SignedDuration::from_mins(crate::daemon::pause::DEFAULT_PAUSE_MINS)
                });
                limits.insert(target.engine.clone(), reset);
                update(&repo.hall, |s| {
                    let entry = s.limits.entry(target.engine.clone()).or_insert(reset);
                    if *entry > now_err && Some(&*entry) != initial.get(&target.engine) {
                        *entry = (*entry).max(reset);
                    } else {
                        *entry = reset;
                    }
                });
                last_error = None;
            }
            Some(Failure::ModelUnavailable { model }) => {
                if model.is_empty() {
                    *model = target.model.clone();
                }
                last_error = None;
                primary_failed |= target == primary;
            }
            Some(Failure::Error { message }) if is_engine_error(message) => {
                let now_err = crate::worker::now();
                let msg = message.clone();
                let is_gate_blocked = msg.starts_with(GATE_BLOCKED);
                // Counted in the shared state, under its lock: two runs that
                // fail at the same time are two failures.
                let add = |entry: &mut EngineBackoff| {
                    entry.failures = entry.failures.saturating_add(1);
                    let secs = engine_backoff_secs(entry.failures);
                    entry.until = entry.until.max(now_err + SignedDuration::from_secs(secs));
                    entry.reason = Some(crate::output::clip(&msg, 120));
                    entry.clone()
                };
                let shared = update(&repo.hall, |s| {
                    add(s.backoffs.entry(target.engine.clone()).or_default())
                });
                match shared {
                    Some(entry) => {
                        backoffs.insert(target.engine.clone(), entry);
                    }
                    None => {
                        add(backoffs.entry(target.engine.clone()).or_default());
                    }
                }
                if is_gate_blocked {
                    blocked = Some(result.clone());
                }
                last_error = Some(msg);
                primary_failed |= target == primary;
            }
            None => {
                let (old, recovered) = update(&repo.hall, |s| {
                    s.backoffs.remove(&target.engine);
                    if target != primary && primary_failed {
                        s.broken.insert(req.role.clone());
                    } else {
                        s.broken.remove(&req.role);
                    }
                    let old = if target == primary {
                        s.last.remove(&req.role)
                    } else {
                        s.last.insert(req.role.clone(), target.clone())
                    };
                    (old, s.exhausted.remove(&req.role))
                })
                .unwrap_or_default();
                if recovered {
                    announce(repo, format!("Engine available: {who} resumed on {target}"));
                } else if target == primary
                    && let Some(from) = old
                    && from != *target
                {
                    announce(
                        repo,
                        format!("Primary restored: {who} switched back from {from} to {target}"),
                    );
                }
                return Ok(result);
            }
            _ => return Ok(result),
        }
        previous = target;
        outcome = Some(result);
    }
    let _ = now;
    // All candidates may already be cooling down. Do not launch a probe
    // or charge usage until a reset or explicit daemon resume.
    let mut result = outcome.unwrap_or_else(not_started);
    if !matches!(result.failure, Some(Failure::TakenOver)) {
        let now_end = crate::worker::now();
        let any_rate_limited = chain
            .iter()
            .any(|t| limits.get(&t.engine).is_some_and(|u| *u > now_end));
        let earliest = if any_rate_limited || skipped_cooling {
            chain
                .iter()
                .filter_map(|t| {
                    let l = limits.get(&t.engine).copied().filter(|u| *u > now_end);
                    let b = backoffs
                        .get(&t.engine)
                        .map(|b| b.until)
                        .filter(|u| *u > now_end);
                    match (l, b) {
                        (Some(a), Some(c)) => Some(a.max(c)),
                        (a, c) => a.or(c),
                    }
                })
                .min()
        } else {
            None
        };
        // One engine that crashed is an error, not an exhausted chain.
        let lone_error = chain.len() == 1 && matches!(result.failure, Some(Failure::Error { .. }));
        let mut message =
            format!("Engines exhausted: {who} has no available engine after {previous}");
        let unavailable = match &result.failure {
            Some(Failure::ModelUnavailable { model }) => Some(format!("model {model} unavailable")),
            _ => None,
        };
        if let Some(e) = last_error.as_ref().or(unavailable.as_ref()) {
            message.push_str(&format!(" ({})", crate::output::clip(e, 120)));
        }
        // Only when no engine succeeded and none is merely cooling down does
        // the item record a failure. A blocked gate is no exception: its
        // reason is in the message. Plan limits alone pause the daemon; an
        // engine that failed by itself makes only this work wait.
        if let Some(kept) = blocked {
            result = kept;
        }
        if let Some(reset) = earliest {
            let failed = chain.iter().find(|t| {
                limits.get(&t.engine).is_none_or(|u| *u <= now_end)
                    && backoffs.get(&t.engine).is_some_and(|b| b.until > now_end)
            });
            result.failure = Some(match failed {
                Some(t) => Failure::CoolingDown {
                    until: reset,
                    reason: why_resting(&backoffs, &t.engine),
                },
                None => Failure::RateLimited { until: Some(reset) },
            });
            message.push_str(&format!(". Retry at {reset}"));
        }
        if !lone_error
            && update(&repo.hall, |s| s.exhausted.insert(req.role.clone())).unwrap_or(true)
        {
            announce(repo, message);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init_repo() -> (tempfile::TempDir, Repo) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(tmp.path()).unwrap();
        crate::git::run(&dir, &["init", "-q", "-b", "main"]).unwrap();
        crate::git::run(&dir, &["config", "user.email", "test@hallmark.invalid"]).unwrap();
        crate::git::run(&dir, &["config", "user.name", "Hallmark Test"]).unwrap();
        crate::git::run(&dir, &["config", "commit.gpgSign", "false"]).unwrap();
        crate::git::run(&dir, &["commit", "-q", "--allow-empty", "-m", "init"]).unwrap();
        let mut repo = Repo::discover(&dir).unwrap();
        repo.config.notify = Some(crate::config::Notify {
            desktop: false,
            ..repo.config.notify()
        });
        repo.hall.create().unwrap();
        (tmp, repo)
    }

    fn failed(failure: Failure) -> RunOutcome {
        RunOutcome {
            result: None,
            raw: String::new(),
            stderr: String::new(),
            exit_code: Some(1),
            duration_ms: 10,
            failure: Some(failure),
            left_running: None,
        }
    }

    fn ok() -> RunOutcome {
        RunOutcome {
            result: None,
            raw: String::new(),
            stderr: String::new(),
            exit_code: Some(0),
            duration_ms: 10,
            failure: None,
            left_running: None,
        }
    }

    fn request(repo: &Repo, fallbacks: &[&str], read_only: bool) -> RunRequest {
        RunRequest {
            role: "reviewer".into(),
            room: "assay".into(),
            model: Some("opus".into()),
            fallbacks: fallbacks.iter().map(|f| f.to_string()).collect(),
            read_only,
            cwd: repo.main_root.clone(),
            ..Default::default()
        }
    }

    /// The adapter's own error for a CLI that isn't there.
    fn not_launched(req: &RunRequest) -> RunOutcome {
        crate::engine::antigravity::run_with_bin(req, "/no/such/agy")
    }

    #[test]
    fn a_reader_and_an_untouched_writer_move_on_from_a_launch_failure() {
        for read_only in [true, false] {
            let (_tmp, repo) = init_repo();
            std::fs::write(repo.main_root.join("earlier"), "partial work").unwrap();
            let req = request(&repo, &["codex:gpt-5"], read_only);
            let mut calls = 0;
            let out = run(&repo, Some(ItemId(1)), &req, |cand| {
                calls += 1;
                Ok(match cand.engine {
                    None => not_launched(cand),
                    Some(_) => ok(),
                })
            })
            .unwrap();
            assert!(out.failure.is_none(), "{:?}", out.failure);
            assert_eq!(calls, 2, "read_only: {read_only}");
        }
    }

    #[test]
    fn work_waits_for_a_limited_fallback_when_the_primary_breaks() {
        for cooling_before in [true, false] {
            let (_tmp, repo) = init_repo();
            let req = request(&repo, &["codex:gpt-5"], true);
            if cooling_before {
                let until = crate::worker::now() + SignedDuration::from_hours(96);
                update(&repo.hall, |s| {
                    s.limits.insert("codex".into(), until);
                });
            }
            let out = run(&repo, Some(ItemId(1)), &req, |cand| {
                Ok(match cand.engine {
                    None => not_launched(cand),
                    Some(_) => failed(Failure::RateLimited { until: None }),
                })
            })
            .unwrap();
            assert!(
                matches!(&out.failure, Some(Failure::CoolingDown { reason, .. })
                    if reason.starts_with("claude failed (could not run ")),
                "cooling before: {cooling_before}: {:?}",
                out.failure
            );
        }
    }

    #[test]
    fn a_stand_in_already_in_use_is_not_announced_again() {
        let (_tmp, repo) = init_repo();
        let req = request(&repo, &["codex:gpt-5"], true);
        for _ in 0..2 {
            run(&repo, Some(ItemId(1)), &req, |cand| {
                Ok(match cand.engine {
                    None => not_launched(cand),
                    Some(_) => ok(),
                })
            })
            .unwrap();
        }
        let log = std::fs::read_to_string(repo.hall.live_log()).unwrap();
        assert_eq!(log.matches("Engine changed").count(), 1, "{log}");
    }

    #[test]
    fn the_floor_names_the_fallback_that_stands_in_for_a_broken_primary() {
        for unavailable in [false, true] {
            let (_tmp, mut repo) = init_repo();
            repo.config.engines.fallback = vec!["codex:gpt-5".into()];
            let req = request(&repo, &["codex:gpt-5"], true);
            let reviewer = |repo: &Repo| {
                role_states(repo)
                    .into_iter()
                    .find(|s| s.role == crate::config::Role::Reviewer)
                    .unwrap()
            };
            run(&repo, Some(ItemId(1)), &req, |cand| {
                Ok(match cand.engine {
                    None if unavailable => failed(Failure::ModelUnavailable {
                        model: String::new(),
                    }),
                    None => not_launched(cand),
                    Some(_) => ok(),
                })
            })
            .unwrap();
            let state = reviewer(&repo);
            assert_eq!((state.status, state.engine.as_str()), ("fallback", "codex"));
            assert!(state.primary.is_some());
            // While primary is in backoff, it stays on fallback without spawning primary.
            if !unavailable {
                let mut spawned = Vec::new();
                run(&repo, Some(ItemId(1)), &req, |cand| {
                    spawned.push(cand.engine.clone());
                    Ok(ok())
                })
                .unwrap();
                assert_eq!(spawned, vec![Some("codex".into())]);
                assert_eq!(reviewer(&repo).status, "fallback");
                // Expire backoff; primary is retried and restored.
                update(&repo.hall, |s| {
                    if let Some(b) = s.backoffs.get_mut("claude") {
                        b.until = crate::worker::now() - SignedDuration::from_secs(1);
                    }
                });
            }
            run(&repo, Some(ItemId(1)), &req, |_| Ok(ok())).unwrap();
            assert_eq!(reviewer(&repo).status, "primary");
        }
    }

    #[test]
    fn the_next_engine_goes_on_from_a_file_the_failed_one_changed() {
        // Untracked, then tracked and already modified before the run.
        for committed in [false, true] {
            let (_tmp, repo) = init_repo();
            let file = repo.main_root.join("earlier");
            if committed {
                std::fs::write(&file, "base").unwrap();
                crate::git::run(&repo.main_root, &["add", "earlier"]).unwrap();
                crate::git::run(&repo.main_root, &["commit", "-q", "-m", "base"]).unwrap();
            }
            std::fs::write(&file, "partial work").unwrap();
            let req = request(&repo, &["codex:gpt-5"], false);
            let mut calls = 0;
            let out = run(&repo, Some(ItemId(1)), &req, |cand| {
                calls += 1;
                if cand.engine.is_none() {
                    std::fs::write(&file, "half-made edit").unwrap();
                    Ok(not_launched(cand))
                } else {
                    assert_eq!(std::fs::read_to_string(&file).unwrap(), "half-made edit");
                    Ok(ok())
                }
            })
            .unwrap();
            assert_eq!(calls, 2, "committed: {committed}");
            assert!(out.failure.is_none(), "{:?}", out.failure);
        }
    }

    #[test]
    fn only_plan_limits_pause_whatever_the_next_engine_fails_with() {
        for unavailable in [true, false] {
            let (_tmp, repo) = init_repo();
            let req = request(&repo, &["codex:gpt-5"], true);
            let out = run(&repo, Some(ItemId(1)), &req, |cand| {
                Ok(match cand.engine {
                    None => failed(Failure::RateLimited { until: None }),
                    Some(_) if unavailable => failed(Failure::ModelUnavailable {
                        model: String::new(),
                    }),
                    Some(_) => not_launched(cand),
                })
            })
            .unwrap();
            let limited = matches!(out.failure, Some(Failure::RateLimited { until: Some(_) }));
            let waits = matches!(out.failure, Some(Failure::CoolingDown { .. }));
            assert!(
                if unavailable { limited } else { waits },
                "{:?}",
                out.failure
            );
        }
    }

    #[test]
    fn one_crash_with_no_fallback_announces_no_exhaustion() {
        let (_tmp, repo) = init_repo();
        let req = request(&repo, &[], true);
        run(&repo, Some(ItemId(1)), &req, |cand| Ok(not_launched(cand))).unwrap();
        assert!(read_state(&repo.hall).exhausted.is_empty());
    }

    #[test]
    fn fallback_chain_continues_on_launch_and_unreadable_errors() {
        let (_tmp, repo) = init_repo();
        let req = RunRequest {
            role: "reviewer".into(),
            room: "assay".into(),
            model: Some("opus".into()),
            fallbacks: vec![
                "antigravity:gemini-4-neon-high".into(),
                "codex:gpt-6.3-astra".into(),
            ],
            read_only: true,
            cwd: repo.main_root.clone(),
            ..Default::default()
        };
        let mut seen = Vec::new();
        let out = run(&repo, Some(ItemId(1)), &req, |cand| {
            let eng = cand.engine.as_deref().unwrap_or("claude").to_string();
            seen.push((eng.clone(), cand.model.clone().unwrap_or_default()));
            match eng.as_str() {
                "claude" => Ok(failed(Failure::RateLimited { until: None })),
                "antigravity" => Ok(failed(Failure::Error {
                    message: "unreadable agy -p output: Error: bad flag".into(),
                })),
                "codex" => Ok(ok()),
                other => panic!("unexpected engine {other}"),
            }
        })
        .unwrap();
        assert!(out.failure.is_none(), "{:?}", out.failure);
        assert_eq!(
            seen,
            vec![
                ("claude".into(), "opus".into()),
                ("antigravity".into(), "gemini-4-neon-high".into()),
                ("codex".into(), "gpt-6.3-astra".into()),
            ]
        );
    }

    #[test]
    fn a_failover_deletes_no_file() {
        let (_tmp, repo) = init_repo();
        let req = RunRequest {
            role: "fixer".into(),
            room: "repair".into(),
            model: Some("sonnet".into()),
            fallbacks: vec!["codex:gpt-6.3-astra".into()],
            read_only: false,
            cwd: repo.main_root.clone(),
            ..Default::default()
        };
        let mut attempts = 0;
        let out = run(&repo, Some(ItemId(2)), &req, |cand| {
            attempts += 1;
            if cand.engine.is_none() {
                std::fs::write(cand.cwd.join("partial.txt"), "dirty").unwrap();
                Ok(failed(Failure::Error {
                    message: "unreadable claude -p output: truncated".into(),
                }))
            } else {
                // Whose file it is can't be told: it may be a person's.
                assert!(cand.cwd.join("partial.txt").exists());
                Ok(ok())
            }
        })
        .unwrap();
        assert_eq!(attempts, 2);
        assert!(out.failure.is_none(), "{:?}", out.failure);
    }

    #[test]
    fn a_denied_permission_fails_over_with_and_without_edits() {
        for edits in [false, true] {
            let (_tmp, repo) = init_repo();
            let req = request(&repo, &["codex:gpt-5"], false);
            let mut calls = 0;
            let out = run(&repo, Some(ItemId(1)), &req, |cand| {
                calls += 1;
                if cand.engine.is_some() {
                    assert_eq!(cand.cwd.join("partial").exists(), edits);
                    return Ok(ok());
                }
                if edits {
                    std::fs::write(cand.cwd.join("partial"), "half").unwrap();
                }
                Ok(failed(Failure::Error {
                    message: format!("{PERMISSION_DENIED}read_file"),
                }))
            })
            .unwrap();
            assert_eq!(calls, 2);
            assert!(out.failure.is_none(), "{:?}", out.failure);
        }
    }

    #[test]
    fn a_writer_whose_gate_is_blocked_hands_its_edits_to_the_next_engine() {
        let (_tmp, repo) = init_repo();
        let req = request(&repo, &["codex:gpt-5"], false);
        let edit = repo.main_root.join("edit");
        let mut calls = 0;
        let out = run(&repo, Some(ItemId(1)), &req, |cand| {
            calls += 1;
            Ok(match cand.engine {
                None => {
                    std::fs::write(&edit, "the fix").unwrap();
                    failed(Failure::Error {
                        message: format!("{GATE_BLOCKED}`cargo test`: operation not permitted"),
                    })
                }
                Some(_) => {
                    assert_eq!(std::fs::read_to_string(&edit).unwrap(), "the fix");
                    ok()
                }
            })
        })
        .unwrap();
        assert!(out.failure.is_none(), "{:?}", out.failure);
        assert_eq!(calls, 2);
    }

    #[test]
    fn a_blocked_gate_waits_for_an_engine_that_is_cooling_down() {
        let (_tmp, repo) = init_repo();
        let req = request(&repo, &["codex:gpt-5"], false);
        let out = run(&repo, Some(ItemId(1)), &req, |cand| {
            Ok(failed(match cand.engine {
                None => Failure::RateLimited { until: None },
                Some(_) => Failure::Error {
                    message: format!("{GATE_BLOCKED}`cargo test`: operation not permitted"),
                },
            }))
        })
        .unwrap();
        // The item waits and keeps its retries; the reason is still kept.
        assert!(
            matches!(out.failure, Some(Failure::CoolingDown { .. })),
            "{:?}",
            out.failure
        );
        let reason = read_state(&repo.hall).backoffs["codex"].reason.clone();
        assert!(reason.unwrap().starts_with(GATE_BLOCKED));
    }

    /// Another worker finds the stand-in out of service while the primary
    /// still runs.
    #[test]
    fn a_stand_in_that_another_run_found_broken_is_not_started() {
        let (_tmp, repo) = init_repo();
        let denied = || {
            failed(Failure::Error {
                message: format!("{PERMISSION_DENIED}read_file"),
            })
        };
        let mine = request(&repo, &["codex:gpt-5"], false);
        let mut other = request(&repo, &[], false);
        other.engine = Some("codex".into());
        other.model = Some("gpt-5".into());
        let mut calls = 0;
        let out = run(&repo, Some(ItemId(1)), &mine, |cand| {
            calls += 1;
            assert!(cand.engine.is_none(), "codex is backing off");
            for _ in 0..2 {
                // Both started before either failed.
                run(&repo, Some(ItemId(2)), &other, |_| {
                    update(&repo.hall, |s| {
                        if let Some(b) = s.backoffs.get_mut("codex") {
                            b.until = Timestamp::UNIX_EPOCH;
                        }
                    });
                    Ok(denied())
                })
                .unwrap();
                update(&repo.hall, |s| {
                    let b = s.backoffs.get_mut("codex").unwrap();
                    if b.failures < 2 {
                        b.until = Timestamp::UNIX_EPOCH;
                    }
                });
            }
            Ok(denied())
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert!(matches!(out.failure, Some(Failure::CoolingDown { .. })));
        assert_eq!(read_state(&repo.hall).backoffs["codex"].failures, 2);
    }

    #[test]
    fn role_states_reflect_active_fallback_and_exhaustion() {
        let (_tmp, mut repo) = init_repo();
        repo.config.engines.fallback = vec!["antigravity:gemini-4-neon-high".into()];
        let initial = role_states(&repo);
        assert_eq!(initial.len(), 5);
        assert!(
            initial
                .iter()
                .all(|r| r.status == "primary" && r.engine == "claude")
        );

        let until = crate::worker::now() + SignedDuration::from_mins(30);
        update(&repo.hall, |s| {
            s.limits.insert("claude".into(), until);
        });
        let on_fallback = role_states(&repo);
        for r in &on_fallback {
            assert_eq!(r.status, "fallback");
            assert_eq!(r.engine, "antigravity");
            assert_eq!(r.model, "gemini-4-neon-high");
            assert!(r.primary.as_deref().unwrap().starts_with("claude:"));
            assert_eq!(r.until, Some(until));
        }

        update(&repo.hall, |s| {
            s.limits.insert("antigravity".into(), until);
        });
        let exhausted = role_states(&repo);
        assert!(
            exhausted
                .iter()
                .all(|r| r.status == "exhausted" && r.until == Some(until))
        );
    }

    #[test]
    fn configured_engines_isolates_cooldown_between_cli_and_same_named_api() {
        let (_tmp, mut repo) = init_repo();
        repo.config = crate::config::Config::parse(
            r#"[roles.fix]
engine = "gemini"
[roles.review]
model = "api:gemini/model"
[engines.providers.gemini]
base_url = "http://127.0.0.1:1"
"#,
        )
        .unwrap();
        let until = crate::worker::now() + SignedDuration::from_mins(30);
        update(&repo.hall, |s| {
            s.limits.insert("gemini".into(), until);
            s.backoffs.entry("gemini".into()).or_default().until = until;
        });
        let engines = configured_engines(Some(&repo));
        let cli = &engines[&EngineProbe::Cli("gemini".into())];
        let api = &engines[&EngineProbe::Api("gemini".into())];
        assert_eq!(cli.until, Some(until));
        assert_eq!(api.until, None);
        assert!(cli.backoff.is_some());
        assert_eq!(api.backoff, None);
    }

    #[test]
    fn per_engine_backoff_escalates_caps_clears_on_success_and_clears_on_upgrade() {
        assert_eq!(engine_backoff_secs(1), 300);
        assert_eq!(engine_backoff_secs(2), 900);
        assert_eq!(engine_backoff_secs(3), 1800);
        assert_eq!(engine_backoff_secs(4), 3600);
        assert_eq!(engine_backoff_secs(99), 3600);

        let (_tmp, repo) = init_repo();
        let req = request(&repo, &["codex:gpt-5"], true);
        // Primary fails with permission denied -> 5m backoff; codex succeeds.
        let out = run(&repo, Some(ItemId(1)), &req, |cand| {
            Ok(match cand.engine {
                None => failed(Failure::Error {
                    message: format!("{PERMISSION_DENIED}read_file"),
                }),
                Some(_) => ok(),
            })
        })
        .unwrap();
        assert!(out.failure.is_none());
        let st = read_state(&repo.hall);
        assert_eq!(st.backoffs["claude"].failures, 1);

        // Expire backoff and fail again -> escalates to failure #2 (900s).
        update(&repo.hall, |s| {
            s.backoffs.get_mut("claude").unwrap().until =
                crate::worker::now() - SignedDuration::from_secs(1);
        });
        let out2 = run(&repo, Some(ItemId(1)), &req, |cand| {
            Ok(match cand.engine {
                None => failed(Failure::Error {
                    message: "sandbox unavailable: cannot start".into(),
                }),
                Some(_) => ok(),
            })
        })
        .unwrap();
        assert!(out2.failure.is_none());
        let st2 = read_state(&repo.hall);
        assert_eq!(st2.backoffs["claude"].failures, 2);

        // Simulate older hall version in state file -> upgrade clears backoffs
        // while preserving provider rate limits.
        let limit_until = crate::worker::now() + SignedDuration::from_mins(20);
        let path = repo.hall.root.join("engine-limits.json");
        let mut raw: State = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        raw.version = Some("0.3.80".into());
        raw.limits.insert("codex".into(), limit_until);
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();

        let upgraded = read_state(&repo.hall);
        assert!(
            upgraded.backoffs.is_empty(),
            "upgrade must clear stale backoffs"
        );
        assert_eq!(upgraded.limits.get("codex"), Some(&limit_until));
    }

    #[test]
    fn writer_incomplete_summary_mentioning_harness_or_permission_denied_is_not_an_engine_error() {
        for summary in [
            "the writer did not finish the change: Blocked: test harness failed on fixture",
            "the writer did not finish the change: Tests failed with permission denied",
        ] {
            assert!(
                !is_engine_error(summary),
                "must not classify writer finish error as engine error: {summary}"
            );
            let (_tmp, repo) = init_repo();
            let req = request(&repo, &["codex:gpt-5"], false);
            let edit = repo.main_root.join("wip.rs");
            let mut calls = 0;
            let out = run(&repo, Some(ItemId(1)), &req, |cand| {
                calls += 1;
                assert!(cand.engine.is_none(), "must not fail over to fallback");
                std::fs::write(&edit, "keep wip\n").unwrap();
                Ok(failed(Failure::Error {
                    message: summary.into(),
                }))
            })
            .unwrap();
            assert_eq!(calls, 1, "must not fail over on writer refusal");
            assert!(matches!(out.failure, Some(Failure::Error { .. })));
            assert!(
                read_state(&repo.hall).backoffs.is_empty(),
                "must not place healthy engine on backoff"
            );
            assert_eq!(
                std::fs::read_to_string(&edit).unwrap(),
                "keep wip\n",
                "must preserve writer's uncommitted edits for ADR 0105 retry"
            );
        }
    }

    #[test]
    fn a_cli_whose_harness_fails_backs_off_and_the_next_engine_takes_over() {
        for why in [
            "harness initialization failed",
            "harness failed",
            "harness error",
        ] {
            let (_tmp, repo) = init_repo();
            let req = request(&repo, &["codex:gpt-5"], false);
            let out = run(&repo, Some(ItemId(1)), &req, |cand| {
                Ok(match cand.engine {
                    None => failed(Failure::Error {
                        message: format!("claude -p failed (exit 1): {why}"),
                    }),
                    Some(_) => ok(),
                })
            })
            .unwrap();
            assert!(out.failure.is_none(), "{why}: {:?}", out.failure);
            assert_eq!(read_state(&repo.hall).backoffs["claude"].failures, 1);
        }
    }

    #[test]
    fn a_run_whose_claim_ran_out_starts_no_engine() {
        // Before its first engine, or between two.
        for (first, read_only) in [(false, false), (false, true), (true, false)] {
            let (_tmp, repo) = init_repo();
            let id = ItemId(1);
            let ttl = SignedDuration::from_mins(if first { -1 } else { 5 });
            let claim = crate::lease::claim(&repo.hall, id, "fixer", "first", ttl).unwrap();
            let mut req = request(&repo, &["codex:gpt-5"], read_only);
            let watch = crate::lease::Watch::new(&repo.hall, &claim);
            assert!(!watch.lost(), "the file is still there");
            req.lease = Some(watch);
            let edit = repo.main_root.join("theirs.rs");
            let out = run(&repo, Some(id), &req, |cand| {
                assert!(!first && cand.engine.is_none(), "an engine started");
                std::fs::write(&edit, "theirs\n").unwrap();
                let file = repo.hall.leases_dir().join("H-0001.json");
                let mut lease: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
                lease["expires"] = "2020-01-01T00:00:00Z".into();
                std::fs::write(&file, lease.to_string()).unwrap();
                Ok(failed(Failure::Error {
                    message: format!("{PERMISSION_DENIED}read_file"),
                }))
            })
            .unwrap();
            assert_eq!(out.failure, Some(Failure::TakenOver));
            assert_eq!(edit.exists(), !first, "the worktree is left as it was");
        }
    }

    #[test]
    fn earliest_unblock_uses_max_of_rate_limit_and_backoff_for_same_engine() {
        let (_tmp, repo) = init_repo();
        let req = request(&repo, &[], true);
        let now = crate::worker::now();
        let limit_until = now + SignedDuration::from_mins(60);
        let backoff_until = now + SignedDuration::from_mins(5);
        update(&repo.hall, |s| {
            s.limits.insert("claude".into(), limit_until);
            s.backoffs.insert(
                "claude".into(),
                EngineBackoff {
                    failures: 1,
                    until: backoff_until,
                    reason: Some("permission denied".into()),
                },
            );
        });
        let out = run(&repo, Some(ItemId(1)), &req, |_| {
            panic!("cooling engine must not be spawned");
        })
        .unwrap();
        assert_eq!(
            out.failure,
            Some(Failure::RateLimited {
                until: Some(limit_until),
            })
        );
    }

    #[test]
    fn a_broken_engine_with_two_models_is_a_failure_not_a_wait() {
        for message in [
            format!("{PERMISSION_DENIED}read_file"),
            format!("{GATE_BLOCKED}`cargo test`: operation not permitted"),
            "could not run claude: not found".into(),
        ] {
            let (_tmp, repo) = init_repo();
            let mut req = request(&repo, &[], false);
            req.fallback_model = Some("sonnet".into());
            let mut calls = 0;
            let out = run(&repo, Some(ItemId(1)), &req, |_| {
                calls += 1;
                Ok(failed(Failure::Error {
                    message: message.clone(),
                }))
            })
            .unwrap();
            assert_eq!(calls, 1);
            assert_eq!(out.failure, Some(Failure::Error { message }));
        }
    }

    #[test]
    fn a_role_rests_only_after_a_failure_and_while_no_engine_can_run() {
        let (_tmp, repo) = init_repo();
        let req = request(&repo, &["codex:gpt-5"], true);
        let now = crate::worker::now();
        let soon = now + SignedDuration::from_mins(5);
        let later = now + SignedDuration::from_hours(3);
        update(&repo.hall, |s| {
            s.limits.insert("claude".into(), later);
        });
        assert_eq!(resting_for(&repo, &req), None, "codex can run");
        update(&repo.hall, |s| {
            s.limits.insert("codex".into(), later);
        });
        assert_eq!(resting_for(&repo, &req), None, "plan limits pause instead");
        update(&repo.hall, |s| {
            s.limits.remove("codex");
            let b = s.backoffs.entry("codex".into()).or_default();
            b.until = soon;
            b.reason = Some("permission denied".into());
        });
        let rest = resting_for(&repo, &req).unwrap();
        assert_eq!(rest.until, soon);
        assert_eq!(rest.reason, "codex failed (permission denied)");
        let probe = EngineProbe::Cli("codex".into());
        let mut repo = repo;
        repo.config.engines.fallback = vec!["codex:gpt-5".into()];
        let status = &configured_engines(Some(&repo))[&probe];
        assert_eq!(status.until, None);
        assert_eq!(status.backoff, Some((soon, "permission denied".into())));
    }
}

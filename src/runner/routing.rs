//! Engine limits are shared by roles in a repository. This cache is advisory:
//! losing it only means trying the preferred engine again.
use super::*;
use std::hash::{Hash, Hasher};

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

#[derive(Default, Serialize, Deserialize)]
struct State {
    limits: BTreeMap<String, Timestamp>,
    last: BTreeMap<String, Target>,
    #[serde(default)]
    exhausted: std::collections::BTreeSet<String>,
    /// Roles whose `last` fallback ran because the primary couldn't run.
    #[serde(default)]
    broken: std::collections::BTreeSet<String>,
}

fn read_state(hall: &crate::journal::Hall) -> State {
    let path = hall.root.join("engine-limits.json");
    let bytes = std::fs::read(&path).unwrap_or_default();
    let mut state: State = serde_json::from_slice(&bytes).unwrap_or_default();
    state
        .limits
        .retain(|_, until| *until > crate::worker::now());
    state
}

fn update<T>(hall: &crate::journal::Hall, f: impl FnOnce(&mut State) -> T) -> Option<T> {
    let path = hall.root.join("engine-limits.json");
    hall.with_repo_lock(|| {
        let bytes = std::fs::read(&path).unwrap_or_default();
        let mut state: State = serde_json::from_slice(&bytes).unwrap_or_default();
        state
            .limits
            .retain(|_, until| *until > crate::worker::now());
        let result = f(&mut state);
        let new = serde_json::to_vec(&state)?;
        if new != bytes
            && (!bytes.is_empty()
                || !state.limits.is_empty()
                || !state.last.is_empty()
                || !state.exhausted.is_empty())
        {
            std::fs::write(path, new)?;
        }
        Ok(result)
    })
    .map_err(|e| hall.live(&format!("engine limit cache: {e}")))
    .ok()
}

pub(crate) fn retry_all(hall: &crate::journal::Hall) {
    update(hall, |s| s.limits.clear());
}

#[derive(Default)]
pub(crate) struct EngineStatus {
    pub until: Option<Timestamp>,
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
    let state = read_state(&repo.hall);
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
        // every engine in the chain is still limited, as in `role_states`.
        let exhausted = state.exhausted.contains(role.as_str())
            && chain.iter().all(|t| state.limits.contains_key(&t.engine));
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
    let state = read_state(&repo.hall);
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
        // A primary that can't run has no limit to show: go by the last run.
        let stand_in = (!state.limits.contains_key(&primary.engine)
            && state.broken.contains(role.as_str()))
        .then(|| state.last.get(role.as_str()))
        .flatten()
        .filter(|t| chain.contains(t) && !state.limits.contains_key(&t.engine));
        if let Some(active) =
            stand_in.or_else(|| chain.iter().find(|t| !state.limits.contains_key(&t.engine)))
        {
            let is_fallback = active != primary;
            RoleState {
                role,
                engine: active.engine.clone(),
                model: active.model.clone(),
                primary: is_fallback.then(|| primary.to_string()),
                status: if is_fallback { "fallback" } else { "primary" },
                until: is_fallback
                    .then(|| state.limits.get(&primary.engine).copied())
                    .flatten(),
            }
        } else {
            let until = chain
                .iter()
                .filter_map(|t| state.limits.get(&t.engine))
                .min()
                .copied();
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
    // The Builder holds a Codex primary before routing (ADR 0109).
    if primary != "codex" && req.codex_requires_consent() {
        chain.retain(|target| target.engine != "codex");
    }
    chain
}

/// Launch failures and unreadable CLI output mean the candidate engine could
/// not run at all, so the fallback chain may try the next engine.
fn is_fallback_error(message: &str) -> bool {
    message.starts_with("could not run ")
        || message.starts_with("unreadable ")
        || message.starts_with("could not prepare ")
}

/// HEAD, the status and a hash of every changed file's content: the status
/// alone stays the same when an already changed file changes again.
fn worktree_state(req: &RunRequest) -> Option<(String, String, u64)> {
    if req.read_only {
        return None;
    }
    let head = crate::git::head(&req.cwd).ok()?;
    let status = crate::git::run(
        &req.cwd,
        &[
            "-c",
            "core.fsmonitor=false",
            "--no-optional-locks",
            "status",
            "--porcelain=v1",
            "--untracked-files=all",
            "-z",
        ],
    )
    .ok()?;
    let list = |args: &[&str]| {
        let mut all = vec!["-c", "core.fsmonitor=false", "--no-optional-locks"];
        all.extend_from_slice(args);
        crate::git::run(&req.cwd, &all).ok()
    };
    let changed = list(&["diff", "--name-only", "--no-renames", "-z", "HEAD"])?;
    let untracked = list(&["ls-files", "--others", "--exclude-standard", "-z"])?;
    let mut hash = std::hash::DefaultHasher::new();
    for name in changed.split('\0').chain(untracked.split('\0')) {
        if name.is_empty() {
            continue;
        }
        let path = req.cwd.join(name);
        name.hash(&mut hash);
        match std::fs::read_link(&path) {
            Ok(to) => to.hash(&mut hash),
            Err(_) => std::fs::read(&path).ok().hash(&mut hash),
        }
    }
    Some((head, status, hash.finish()))
}

pub(super) fn run(
    repo: &Repo,
    item: Option<ItemId>,
    req: &RunRequest,
    mut attempt: impl FnMut(&RunRequest) -> Result<RunOutcome>,
) -> Result<RunOutcome> {
    let chain = targets(repo, req);
    let primary = &chain[0];
    let who = format!("{} {}", label(item), req.role);
    let (mut limits, last) = update(&repo.hall, |s| {
        (s.limits.clone(), s.last.get(&req.role).cloned())
    })
    .unwrap_or_default();
    let initial = limits.clone();
    let mut previous = last.as_ref().unwrap_or(primary);
    let mut last_error: Option<String> = None;
    // Whether the primary was tried and couldn't run, with no limit to show.
    let mut primary_failed = false;
    let mut outcome: Option<RunOutcome> = None;
    // The primary's own crash, returned if no other engine can stand in: a
    // fallback's limit mustn't pause the loop over it.
    let mut crashed: Option<RunOutcome> = None;
    // A run whose gate the sandbox refused, returned likewise: its edits are
    // made, and a limit elsewhere mustn't pause the loop and hide why.
    let mut blocked: Option<RunOutcome> = None;
    for target in &chain {
        if limits.contains_key(&target.engine) {
            continue;
        }
        if let Some(ref mut prior) = outcome
            && req.lease.as_ref().is_some_and(|l| l.lost())
        {
            prior.failure = Some(Failure::TakenOver);
            break;
        }
        let mut next = req.clone();
        // A stand-in this role already runs on isn't a change.
        if target != primary && target != previous && last.as_ref() != Some(target) {
            let change = if previous.engine == target.engine {
                "Model changed"
            } else {
                "Engine changed"
            };
            let reason = match limits.get(&previous.engine) {
                Some(until) => format!("rate-limited until {until}"),
                None => last_error
                    .as_deref()
                    .map(|e| crate::output::clip(e, 120))
                    .unwrap_or_else(|| "unavailable".into()),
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
        let before = worktree_state(req);
        let mut result = attempt(&next)?;
        match &mut result.failure {
            Some(Failure::RateLimited { until }) => {
                let now = crate::worker::now();
                let reset = until.filter(|u| *u > now).unwrap_or_else(|| {
                    now + SignedDuration::from_mins(crate::daemon::pause::DEFAULT_PAUSE_MINS)
                });
                limits.insert(target.engine.clone(), reset);
                update(&repo.hall, |s| {
                    let entry = s.limits.entry(target.engine.clone()).or_insert(reset);
                    if *entry > now && Some(&*entry) != initial.get(&target.engine) {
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
            Some(Failure::Error { message })
                if is_fallback_error(message)
                    && (req.read_only
                        // The edits are made and only their check is missing:
                        // the next engine goes on from them.
                        || message.starts_with(GATE_BLOCKED)
                        || (before.is_some() && worktree_state(req) == before)) =>
            {
                last_error = Some(message.clone());
                if message.starts_with(GATE_BLOCKED) {
                    blocked = Some(result.clone());
                }
                if target == primary {
                    primary_failed = true;
                    crashed = Some(result.clone());
                }
            }
            None => {
                let (old, recovered) = update(&repo.hall, |s| {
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
    // All candidates may already be cooling down. Do not launch a probe
    // or charge usage until a reset or explicit daemon resume.
    let mut result = outcome.unwrap_or_else(|| RunOutcome {
        result: None,
        raw: String::new(),
        stderr: String::new(),
        exit_code: None,
        duration_ms: 0,
        failure: Some(Failure::RateLimited { until: None }),
        left_running: None,
    });
    if !matches!(result.failure, Some(Failure::TakenOver)) {
        let kept = blocked.or(crashed);
        let earliest = chain
            .iter()
            .filter_map(|t| limits.get(&t.engine))
            .min()
            .copied()
            .filter(|_| kept.is_none());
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
        // An engine that is only cooling down will be back: pause, don't hold,
        // whatever the last one failed with.
        if let Some(reset) = earliest {
            result.failure = Some(Failure::RateLimited { until: Some(reset) });
            message.push_str(&format!(". Retry at {reset}"));
        }
        if !lone_error
            && update(&repo.hall, |s| s.exhausted.insert(req.role.clone())).unwrap_or(true)
        {
            announce(repo, message);
        }
        if let Some(kept) = kept {
            result = kept;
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
    fn a_crashed_primary_is_not_paused_by_a_limited_fallback() {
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
                matches!(&out.failure, Some(Failure::Error { message })
                    if message.starts_with("could not run ")),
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
            run(&repo, Some(ItemId(1)), &req, |_| Ok(ok())).unwrap();
            assert_eq!(reviewer(&repo).status, "primary");
        }
    }

    #[test]
    fn a_writer_that_changed_a_changed_file_stays_on_its_engine() {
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
                std::fs::write(&file, "half-made edit").unwrap();
                Ok(not_launched(cand))
            })
            .unwrap();
            assert_eq!(calls, 1, "committed: {committed}");
            assert!(matches!(out.failure, Some(Failure::Error { .. })));
        }
    }

    #[test]
    fn a_cooling_engine_pauses_whatever_the_next_one_fails_with() {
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
            assert!(
                matches!(out.failure, Some(Failure::RateLimited { until: Some(_) })),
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
    fn writer_fallback_stops_if_worktree_was_modified_before_error() {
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
            std::fs::write(cand.cwd.join("partial.txt"), "dirty").unwrap();
            Ok(failed(Failure::Error {
                message: "unreadable claude -p output: truncated".into(),
            }))
        })
        .unwrap();
        assert_eq!(attempts, 1);
        assert!(matches!(out.failure, Some(Failure::Error { .. })));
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
    fn a_blocked_gate_on_a_stand_in_is_not_hidden_by_the_primarys_limit() {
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
        assert!(
            matches!(&out.failure, Some(Failure::Error { message })
                if message.starts_with(GATE_BLOCKED)),
            "{:?}",
            out.failure
        );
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
        });
        let engines = configured_engines(Some(&repo));
        let cli = &engines[&EngineProbe::Cli("gemini".into())];
        let api = &engines[&EngineProbe::Api("gemini".into())];
        assert_eq!(cli.until, Some(until));
        assert_eq!(api.until, None);
    }
}

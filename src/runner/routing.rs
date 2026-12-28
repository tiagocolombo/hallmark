//! Engine limits are shared by roles in a repository. This cache is advisory:
//! losing it only means trying the preferred engine again.
use super::*;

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
        if let Some(active) = chain.iter().find(|t| !state.limits.contains_key(&t.engine)) {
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
    targets_for(
        &repo.config,
        primary,
        req.model.as_deref().unwrap_or_default(),
        &req.fallbacks,
        req.fallback_model.as_deref(),
    )
}

/// Launch failures and unreadable CLI output mean the candidate engine could
/// not run at all, so the fallback chain may try the next engine.
fn is_fallback_error(message: &str) -> bool {
    message.starts_with("could not run ")
        || message.starts_with("unreadable ")
        || message.starts_with("could not prepare ")
}

fn worktree_state(req: &RunRequest) -> Option<(String, String)> {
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
    Some((head, status))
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
    let mut outcome: Option<RunOutcome> = None;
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
        if target != primary && target != previous {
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
            }
            Some(Failure::Error { message })
                if is_fallback_error(message)
                    && (req.read_only || (before.is_some() && worktree_state(req) == before)) =>
            {
                last_error = Some(message.clone());
            }
            None => {
                let (old, recovered) = update(&repo.hall, |s| {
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
        let earliest = chain
            .iter()
            .filter_map(|t| limits.get(&t.engine))
            .min()
            .copied();
        let mut message =
            format!("Engines exhausted: {who} has no available engine after {previous}");
        if let Some(reset) = earliest {
            if matches!(result.failure, Some(Failure::RateLimited { .. })) {
                result.failure = Some(Failure::RateLimited { until: Some(reset) });
            }
            message.push_str(&format!(". Retry at {reset}"));
        }
        if update(&repo.hall, |s| s.exhausted.insert(req.role.clone())).unwrap_or(true) {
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
        let repo = Repo::discover(&dir).unwrap();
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
}

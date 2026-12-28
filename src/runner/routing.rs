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

fn announce(repo: &Repo, message: String) {
    repo.hall.live(&message);
    crate::notify::fallback(repo, &message);
}

fn targets(repo: &Repo, req: &RunRequest) -> Vec<Target> {
    let primary = req.engine.as_deref().unwrap_or("claude");
    let mut chain = vec![Target {
        engine: primary.into(),
        model: req.model.clone().unwrap_or_default(),
    }];
    for spec in req.fallbacks.iter().chain(&req.fallback_model) {
        let (engine, model) = crate::engine::parse_model_spec(spec, &repo.config);
        let target = Target {
            engine: engine.unwrap_or_else(|| primary.into()),
            model,
        };
        if !chain.contains(&target) {
            chain.push(target);
        }
    }
    chain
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
                None => "unavailable".into(),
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
            }
            Some(Failure::ModelUnavailable { model }) => {
                if model.is_empty() {
                    *model = target.model.clone();
                }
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
            result.failure = Some(Failure::RateLimited { until: Some(reset) });
            message.push_str(&format!(". Retry at {reset}"));
        }
        if update(&repo.hall, |s| s.exhausted.insert(req.role.clone())).unwrap_or(true) {
            announce(repo, message);
        }
    }
    Ok(result)
}

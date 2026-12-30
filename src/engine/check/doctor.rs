//! Non-generating readiness probes for the engines selected by doctor.
use super::{CLIS, EngineState, ask, check_cli, keys, locate, lookup_provider, time_limit};
use crate::config::{ApiKind, Config};
use crate::runner::routing::EngineProbe;
use serde_json::Value;

type Problem = (String, String);

pub(crate) fn plugin_installed() -> bool {
    locate(&crate::config::Tool::Claude.command())
        .and_then(|path| ask(&path, &["plugin", "list", "--json"]))
        .is_some_and(|a| a.out.contains("hallmark@hallmark"))
}

pub(crate) fn probe(engine: &EngineProbe, config: &Config) -> (String, Option<String>) {
    let name = match engine {
        EngineProbe::Api(name) => {
            return match api(name, config) {
                Ok(detail) => (detail.into(), None),
                Err((reason, fix)) => (reason, Some(fix)),
            };
        }
        EngineProbe::Cli(name) => name.as_str(),
    };
    if let Some(tool) = CLIS.into_iter().find(|t| t.name() == name) {
        let c = check_cli(tool, false);
        let detail = match &c.version {
            Some(v) => format!("{v}. {}", c.detail),
            None => c.detail,
        };
        let fix = match c.state {
            EngineState::Unknown if c.version.is_none() => Some(format!(
                "repair {name} or set tools.{name} to a runnable executable"
            )),
            // Not knowing isn't signed out: the credential may be in the
            // environment or the OS keychain. Only a reported block fails.
            EngineState::Unknown => c
                .steps
                .iter()
                .find(|s| s.kind == "account")
                .map(|s| s.command.clone()),
            _ => c.steps.first().map(|s| s.command.clone()),
        };
        return (detail, fix);
    }
    if let Some((_, adapter)) = config
        .engines
        .custom
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
    {
        // Never pass the configured prompt arguments or any stdin.
        let answer = locate(adapter.command.trim()).and_then(|path| ask(&path, &["--version"]));
        if let Some(a) = answer {
            if let Some((reason, fix)) = blocked(&a.out) {
                return (reason, Some(fix));
            }
            if a.ok {
                return ("Custom command is runnable.".into(), None);
            }
        }
    }
    (
        "Custom command cannot run --version.".into(),
        Some(format!(
            "install the adapter or correct engines.custom.{name}.command"
        )),
    )
}

fn limited(reset: Option<jiff::Timestamp>) -> Problem {
    let until = reset.map(|t| format!(" until {t}")).unwrap_or_default();
    (
        format!("rate-limited{until}"),
        format!("wait{until} before retrying"),
    )
}

/// Interpret status messages without echoing raw diagnostics or credentials.
pub(super) fn blocked(text: &str) -> Option<Problem> {
    account_status(&serde_json::from_str(text).unwrap_or_default(), text, None)
}

fn account_status(status: &Value, text: &str, retry: Option<jiff::Timestamp>) -> Option<Problem> {
    let message = if status.is_object() {
        ["status", "message", "error", "code"]
            .iter()
            .filter_map(|k| status.get(k))
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        text.to_string()
    };
    let lower = message.to_ascii_lowercase();
    if status["suspended"] == true || lower.contains("suspended") {
        return Some((
            "account suspended".into(),
            "contact the provider to restore the account".into(),
        ));
    }
    let limit = crate::runner::rate_limit(&message);
    // Credit and billing wording only: Google calls every 429, a per-minute
    // limit included, `RESOURCE_EXHAUSTED`.
    if status["exhausted"] == true
        || status["credits"].as_f64() == Some(0.0)
        || [
            "credits exhausted",
            "credit exhausted",
            "credits are exhausted",
            "insufficient_quota",
            "insufficient credits",
            "out of credits",
            "no credits remaining",
            "credit balance is too low",
        ]
        .iter()
        .any(|p| lower.contains(p))
        || (lower.contains("credit") && limit.is_some())
    {
        return Some((
            "credits exhausted".into(),
            "add credits or check the provider's billing settings".into(),
        ));
    }
    if status["rateLimited"] == true
        || status["rate_limited"] == true
        || lower.contains("rate-limited")
        || limit.is_some()
    {
        let reset = ["resetAt", "reset_at", "resetsAt"].iter().find_map(|key| {
            status[key]
                .as_str()
                .and_then(|s| s.parse().ok())
                .or_else(|| {
                    status[key]
                        .as_i64()
                        .and_then(|s| jiff::Timestamp::from_second(s).ok())
                })
        });
        return Some(limited(reset.or(retry).or(limit.flatten())));
    }
    None
}

#[test]
fn doctor_engine_structured_account_limits() {
    for text in [
        r#"{"rateLimited":true,"resetAt":"2099-01-01T00:00:00Z"}"#,
        r#"{"rate_limited":true,"reset_at":4070908800}"#,
        r#"{"rateLimited":true,"resetsAt":4070908800}"#,
    ] {
        let (detail, fix) = blocked(text).unwrap();
        assert_eq!(detail, "rate-limited until 2099-01-01T00:00:00Z");
        assert!(fix.contains("2099-01-01T00:00:00Z"));
    }
    for text in [r#"{"exhausted":true}"#, r#"{"credits":0}"#] {
        assert_eq!(blocked(text).unwrap().0, "credits exhausted");
    }
}

/// The wait in a Google error body, `"retryDelay": "37s"`, in whole seconds.
fn retry_delay(body: &Value) -> Option<u32> {
    body["error"]["details"].as_array()?.iter().find_map(|d| {
        let secs: f64 = d["retryDelay"].as_str()?.strip_suffix('s')?.parse().ok()?;
        Some(secs.ceil() as u32)
    })
}

/// Google answers a bad key with HTTP 400, not 401.
fn invalid_key(body: &str) -> bool {
    ["API_KEY_INVALID", "API key not valid", "Incorrect API key"]
        .iter()
        .any(|p| body.contains(p))
}

fn api(name: &str, config: &Config) -> Result<&'static str, Problem> {
    let configure = || {
        (
            "Invalid provider configuration.".into(),
            format!("check engines.providers.{name}.base_url and headers"),
        )
    };
    let p = lookup_provider(name, config).ok_or_else(configure)?;
    let base = p.base_url.trim_end_matches('/');
    let uri = base.parse::<ureq::http::Uri>().map_err(|_| configure())?;
    let host = uri.host().ok_or_else(configure)?;
    if !matches!(uri.scheme_str(), Some("http" | "https")) || uri.query().is_some() {
        return Err(configure());
    }
    // OpenRouter's model list is public; only its key endpoint checks the key.
    let openrouter = p.kind == ApiKind::OpenaiCompatible
        && (name.eq_ignore_ascii_case("openrouter") || host == "openrouter.ai");
    let key = keys::resolve(name, &p);
    let auth = || {
        let hint = p
            .api_key_env
            .as_ref()
            .map(|v| format!("set {v} or "))
            .unwrap_or_default();
        (
            "API key missing or rejected.".into(),
            format!("{hint}hall engines key set {name} --stdin"),
        )
    };
    if crate::engine::api::needs_key(&p) && key.is_none() {
        return Err(auth());
    }
    let (url, header) = match p.kind {
        ApiKind::OpenaiCompatible if openrouter => (format!("{base}/key"), "Authorization"),
        ApiKind::OpenaiCompatible => (format!("{base}/models"), "Authorization"),
        ApiKind::Anthropic => {
            let base = base
                .strip_suffix("/v1/messages")
                .or_else(|| base.strip_suffix("/v1"))
                .unwrap_or(base);
            (format!("{base}/v1/models"), "x-api-key")
        }
        ApiKind::Gemini => (format!("{base}/v1beta/models"), "x-goog-api-key"),
    };
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(time_limit()))
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .new_agent();
    let mut req = agent.get(&url);
    if p.kind == ApiKind::Anthropic {
        req = req.header("anthropic-version", "2023-06-01");
    }
    if let Some((secret, _)) = &key {
        let value = if p.kind == ApiKind::OpenaiCompatible {
            format!("Bearer {secret}")
        } else {
            secret.clone()
        };
        req = req.header(header, &value);
    }
    for (k, v) in &p.headers {
        req = req.header(k, v);
    }
    let unreachable = || {
        (
            "Provider endpoint unreachable.".into(),
            format!(
                "start the provider or check engines.providers.{name}.base_url and connectivity"
            ),
        )
    };
    let mut response = req.call().map_err(|_| unreachable())?;
    let code = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_string()
        .unwrap_or_default();
    let json: Value = serde_json::from_str(&body).unwrap_or_default();
    let after = |secs: u32| {
        crate::worker::now()
            .checked_add(jiff::SignedDuration::from_secs(secs.into()))
            .ok()
    };
    let retry = response
        .headers()
        .get("retry-after")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| {
            s.parse()
                .ok()
                .and_then(after)
                .or_else(|| jiff::Timestamp::try_from(httpdate::parse_http_date(s).ok()?).ok())
        })
        .or_else(|| retry_delay(&json).and_then(after));
    let model_catalogue = matches!(code, 200..=299) && !openrouter && json.is_array();
    if !model_catalogue && let Some(problem) = account_status(&json, &body, retry) {
        return Err(problem);
    }
    let listed = if openrouter {
        json["data"].is_object()
    } else {
        json.is_array() || json["data"].is_array() || json["models"].is_array()
    };
    match code {
        200..=299 if !json["error"].is_null() => Err(auth()),
        200..=299
            if openrouter
                && json["data"]["limit_remaining"]
                    .as_f64()
                    .is_some_and(|left| left <= 0.0) =>
        {
            Err((
                "credits exhausted".into(),
                "add credits or raise the key's limit".into(),
            ))
        }
        200..=299 if listed => Ok(if key.is_some() {
            "Provider reachable with API key."
        } else {
            "Provider reachable without a key."
        }),
        401 | 403 => Err(auth()),
        400 if invalid_key(&body) => Err(auth()),
        402 => Err((
            "credits exhausted".into(),
            "check billing and add credits".into(),
        )),
        429 => Err(limited(retry)),
        _ => Err((
            format!("Provider model list unavailable (HTTP {code})."),
            unreachable().1,
        )),
    }
}

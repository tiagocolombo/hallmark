//! Integration tests for multi-provider engines, direct API keys,
//! `hall explain`, `hall mcp`, harness setup, git hooks, and `hall doctor --factory`.

use std::fs;
use std::io::Write;
use std::process::Stdio;

use crate::common::{Env, git};

fn doctor_engine<'a>(report: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    let rows: Vec<_> = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["name"] == name)
        .collect();
    assert_eq!(rows.len(), 1, "{name}: {report}");
    let row = rows[0];
    if row["ok"] == false {
        assert_eq!(report["healthy"], false);
        assert!(row["fix"].is_string());
        assert!(report["next"].as_array().unwrap().contains(&row["fix"]));
    }
    row
}

#[cfg(unix)]
#[test]
fn doctor_engine_uninitialized_checkout_skips_repo_probes() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::new();
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let stub = env.repo.join("adapter");
    fs::write(&stub, "#!/bin/sh\ntouch started\n").unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        env.repo.join(".hallmark.toml"),
        format!(
            r#"[engines.custom.mine]
command = "./adapter"
[engines.providers.openai]
base_url = "http://{}"
api_key_env = "TEST_DOCTOR_KEY"
"#,
            server.server_addr()
        ),
    )
    .unwrap();
    git(&env.repo, &["add", "."]);
    git(&env.repo, &["commit", "-qm", "Configure engines"]);
    let out = env
        .std_cmd(&env.repo)
        .env("TEST_DOCTOR_KEY", "private")
        .arg("doctor")
        .output()
        .unwrap();
    let report = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doctor_engine(&report, "repo")["ok"], false);
    assert!(!env.repo.join("started").exists());
    assert!(server.try_recv().unwrap().is_none());

    // `hall setup --defaults` runs `hall init` before `hall doctor`; that
    // automatic initialization must not trust a cloned `.hallmark.toml`.
    let setup_out = env
        .std_cmd(&env.repo)
        .env("HOME", &env.root)
        .env("TEST_DOCTOR_KEY", "private")
        .args([
            "setup",
            "--defaults",
            "--no-daemon",
            "--no-notify",
            "--no-statusline",
        ])
        .output()
        .unwrap();
    assert!(
        setup_out.status.success(),
        "{}",
        String::from_utf8_lossy(&setup_out.stdout)
    );
    assert!(!env.repo.join("started").exists());
    assert!(server.try_recv().unwrap().is_none());
}

#[cfg(unix)]
#[test]
fn doctor_engine_failed_version_and_custom_limit_need_repairs() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::initialized();
    let stub = env.root.join("adapter");
    fs::write(&stub, "#!/bin/sh\necho '{\"credits\":0}'\n").unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        env.repo.join(".hallmark.toml"),
        format!("[engines.custom.mine]\ncommand = '{}'\n", stub.display()),
    )
    .unwrap();
    let out = env
        .std_cmd(&env.repo)
        .env("HALL_CLAUDE", "/usr/bin/false")
        .arg("doctor")
        .output()
        .unwrap();
    let report = serde_json::from_slice(&out.stdout).unwrap();
    let cli = doctor_engine(&report, "claude");
    assert_eq!(cli["ok"], false);
    assert!(cli["fix"].as_str().unwrap().contains("repair claude"));
    let custom = doctor_engine(&report, "mine");
    assert_eq!(custom["ok"], false);
    assert_eq!(custom["detail"], "credits exhausted");

    // A custom adapter returning a JSON array containing a suspension message
    // must still be caught (only successful API model catalogues skip arrays).
    fs::write(&stub, "#!/bin/sh\necho '[\"account suspended\"]'\n").unwrap();
    let out = env
        .std_cmd(&env.repo)
        .env("HALL_CLAUDE", "/usr/bin/false")
        .arg("doctor")
        .output()
        .unwrap();
    let report = serde_json::from_slice(&out.stdout).unwrap();
    let custom = doctor_engine(&report, "mine");
    assert_eq!(custom["ok"], false);
    assert_eq!(custom["detail"], "account suspended");
}

#[test]
fn doctor_engine_api_named_like_cli_probes_only_provider() {
    let env = Env::initialized();
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    fs::write(
        env.repo.join(".hallmark.toml"),
        format!(
            r#"[roles.review]
model = "api:gemini/model"
[engines.providers.gemini]
base_url = "http://{}"
"#,
            server.server_addr()
        ),
    )
    .unwrap();
    let handle = std::thread::spawn(move || {
        let req = server
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap()
            .unwrap();
        assert_eq!(req.url(), "/models");
        req.respond(tiny_http::Response::from_string(r#"{"data":[]}"#))
            .unwrap();
    });
    let out = env
        .std_cmd(&env.repo)
        .env("HALL_GEMINI", env.root.join("absent"))
        .arg("doctor")
        .output()
        .unwrap();
    let report = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doctor_engine(&report, "api:gemini")["ok"], true);
    assert!(
        !report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["name"] == "gemini")
    );
    handle.join().unwrap();
}

#[cfg(unix)]
#[test]
fn doctor_engine_cooldown_isolated_between_cli_and_same_named_api() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::initialized();
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let stub = env.root.join("gemini");
    fs::write(&stub, "#!/bin/sh\necho v1\n").unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        env.repo.join(".hallmark.toml"),
        format!(
            r#"[roles.fix]
engine = "gemini"
[roles.review]
model = "api:gemini/model"
[engines.providers.gemini]
base_url = "http://{}"
"#,
            server.server_addr()
        ),
    )
    .unwrap();
    fs::write(
        env.repo.join(".git/hallmark/engine-limits.json"),
        r#"{"limits":{"gemini":"2099-01-01T00:00:00Z"},"last":{}}"#,
    )
    .unwrap();
    let handle = std::thread::spawn(move || {
        let req = server
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap()
            .unwrap();
        assert_eq!(req.url(), "/models");
        req.respond(tiny_http::Response::from_string(r#"{"data":[]}"#))
            .unwrap();
    });
    let home = env.root.join("empty-home");
    let out = env
        .std_cmd(&env.repo)
        .env("HALL_GEMINI", &stub)
        .env("HOME", &home)
        .env("XDG_DATA_HOME", &home)
        .env_remove("GEMINI_API_KEY")
        .arg("doctor")
        .output()
        .unwrap();
    let report = serde_json::from_slice(&out.stdout).unwrap();
    let cli = doctor_engine(&report, "gemini");
    assert_eq!(cli["ok"], false, "{cli}");
    assert!(
        cli["detail"]
            .as_str()
            .unwrap()
            .contains("rate-limited until 2099-01-01"),
        "{cli}"
    );
    let api = doctor_engine(&report, "api:gemini");
    assert_eq!(api["ok"], true, "{api}");
    handle.join().unwrap();
}

#[cfg(unix)]
#[test]
fn doctor_engines_probe_only_configured_status_and_preserve_limits() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::initialized();
    let stub = env.root.join("stub");
    fs::write(
        &stub,
        r#"#!/bin/sh
echo "$*" >> calls
case "$*" in
  --version) echo v1 ;;
  "auth status") echo "$AUTH" ;;
  "login status") echo "$LOGIN" >&2 ;;
  "plugin list --json") echo '["hallmark@hallmark"]' ;;
  *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        env.repo.join(".hallmark.toml"),
        format!(
            r#"[roles.review]
engine = "codex"
fallback = ["codex:other"]
[engines]
fallback = ["CODEX:gpt"]
[engines.custom.mine]
command = "{}"
"#,
            stub.display()
        ),
    )
    .unwrap();
    // Install the local plugin files so the "plugin" check depends only on
    // whether the stubbed Claude CLI reports hallmark@hallmark as installed.
    let _ = env.hall(&env.repo, &["setup", "claude"]);
    let run = |auth, login| {
        let out = env
            .std_cmd(&env.repo)
            .env("HALL_CLAUDE", &stub)
            .env("HALL_CODEX", &stub)
            .env("HALL_GEMINI", &stub)
            .env("HALL_OPENCODE", &stub)
            .env("AUTH", auth)
            .env("LOGIN", login)
            .args(["doctor", "--json"])
            .output()
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    let ready = r#"{"loggedIn":true}"#;
    let report = run(ready, "Logged in");
    for name in ["claude", "codex", "mine"] {
        assert_eq!(doctor_engine(&report, name)["ok"], true);
    }
    for name in ["gemini", "opencode", "antigravity", "openai"] {
        assert!(
            !report["checks"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["name"] == name)
        );
    }
    let calls = fs::read_to_string(env.repo.join("calls")).unwrap();
    assert_eq!(calls.lines().filter(|s| *s == "--version").count(), 3);
    assert_eq!(calls.lines().count(), 6, "{calls}");
    let out = run(r#"{"loggedIn":false}"#, "Not logged in");
    assert_eq!(doctor_engine(&out, "plugin")["ok"], true);
    for (name, login) in [("claude", "claude auth login"), ("codex", "codex login")] {
        assert!(
            doctor_engine(&out, name)["fix"]
                .as_str()
                .unwrap()
                .contains(login)
        );
    }
    let out = run(r#"{"loggedIn":true,"suspended":true}"#, "credits exhausted");
    for (name, reason) in [("claude", "suspended"), ("codex", "exhausted")] {
        let row = doctor_engine(&out, name);
        assert_eq!(row["ok"], false);
        assert!(row["detail"].as_str().unwrap().contains(reason));
    }
    let path = env.repo.join(".git/hallmark/engine-limits.json");
    let state = r#"{"limits":{"codex":"2099-01-01T00:00:00Z","claude":"2000-01-01T00:00:00Z"},"last":{},"exhausted":["reviewer"]}"#;
    fs::write(&path, state).unwrap();
    let out = run(ready, "Logged in");
    assert_eq!(doctor_engine(&out, "claude")["ok"], true);
    let limited = doctor_engine(&out, "codex");
    assert_eq!(limited["ok"], false);
    for part in ["rate-limited", "2099-01-01", "exhausted"] {
        assert!(limited["detail"].as_str().unwrap().contains(part));
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), state);
    // An exhaustion whose limits have all reset no longer holds.
    fs::write(
        &path,
        r#"{"limits":{"codex":"2000-01-01T00:00:00Z"},"last":{},"exhausted":["reviewer"]}"#,
    )
    .unwrap();
    let out = run(ready, "Logged in");
    let reset = doctor_engine(&out, "codex");
    assert_eq!(reset["ok"], true, "{reset}");
    // One engine of a chain still limited doesn't mark the recovered one.
    fs::write(
        env.repo.join(".hallmark.toml"),
        "[roles.review]\nengine = \"claude\"\nfallback = [\"codex:other\"]\n",
    )
    .unwrap();
    fs::write(
        &path,
        r#"{"limits":{"claude":"2099-01-01T00:00:00Z","codex":"2000-01-01T00:00:00Z"},"last":{},"exhausted":["reviewer"]}"#,
    )
    .unwrap();
    let out = run(ready, "Logged in");
    let recovered = doctor_engine(&out, "codex");
    assert_eq!(recovered["ok"], true, "{recovered}");
    for name in ["claude", "codex"] {
        let row = doctor_engine(&out, name);
        let detail = row["detail"].as_str().unwrap();
        assert!(!detail.contains("chain exhausted"), "{row}");
    }
    fs::remove_file(&path).unwrap();
    let out = run(ready, "Not authenticated");
    assert!(
        doctor_engine(&out, "codex")["fix"]
            .as_str()
            .unwrap()
            .contains("codex login")
    );
}

#[test]
fn doctor_engine_sources_and_missing_tools() {
    let env = Env::initialized();
    fs::write(
        env.repo.join(".hallmark.toml"),
        r#"[engines]
vendor = "google"
fallback = ["opencode:m"]
[budget.review]
model = "codex:x"
[roles.fix]
fallback = ["gemini:y", "api:google/z"]
[engines.custom.missing]
command = "no-such-hall-engine"
"#,
    )
    .unwrap();
    // A cooldown recorded under `api` belongs to the provider's row.
    fs::write(
        env.repo.join(".git/hallmark/engine-limits.json"),
        r#"{"limits":{"api":"2099-01-01T00:00:00Z"},"last":{}}"#,
    )
    .unwrap();
    let mut cmd = env.std_cmd(&env.repo);
    for name in ["ANTIGRAVITY", "CODEX", "GEMINI", "OPENCODE"] {
        cmd.env(format!("HALL_{name}"), env.root.join("absent"));
    }
    let out = cmd
        .env_remove("GEMINI_API_KEY")
        .arg("doctor")
        .output()
        .unwrap();
    let report = serde_json::from_slice(&out.stdout).unwrap();
    for name in [
        "antigravity",
        "codex",
        "gemini",
        "opencode",
        "missing",
        "google",
    ] {
        assert_eq!(doctor_engine(&report, name)["ok"], false);
    }
    let google = doctor_engine(&report, "google");
    assert!(
        google["fix"]
            .as_str()
            .unwrap()
            .contains("hall engines key set google")
    );
    let detail = google["detail"].as_str().unwrap();
    assert!(detail.contains("rate-limited until 2099-01-01"), "{detail}");
}

#[test]
fn doctor_engine_api_checks_keys_limits_and_reachability_without_inference() {
    let env = Env::initialized();
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let addr = server.server_addr();
    fs::write(
        env.repo.join(".hallmark.toml"),
        format!(
            r#"[engines.providers.local]
base_url = "http://{addr}/local"
[engines.providers.remote]
base_url = "http://{addr}/remote"
api_key_env = "TEST_DOCTOR_KEY"
[engines.providers.stored]
base_url = "http://{addr}/stored"
kind = "anthropic"
[engines.providers.limited]
base_url = "http://{addr}/limited"
kind = "gemini"
[engines.providers.down]
base_url = "http://127.0.0.1:0"
[engines.providers.invalid]
base_url = "http://{addr}/invalid"
[engines.providers.catalogue]
base_url = "http://{addr}/catalogue"
[engines.providers.dated]
base_url = "http://{addr}/dated"
"#
        ),
    )
    .unwrap();
    let key = env.hall(
        &env.repo,
        &[
            "engines",
            "key",
            "set",
            "stored",
            "--value",
            "stored-secret",
        ],
    );
    assert_eq!(key.code, 0);
    let handle = std::thread::spawn(move || {
        for _ in 0..7 {
            let req = server
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
                .unwrap();
            assert_eq!(req.method(), &tiny_http::Method::Get);
            let header = |name| {
                req.headers()
                    .iter()
                    .find(|h| h.field.equiv(name))
                    .map(|h| h.value.as_str())
            };
            let (code, body) = match req.url() {
                "/local/models" => {
                    assert_eq!(header("Authorization"), None);
                    (200, r#"{"data":[]}"#)
                }
                "/stored/v1/models" => {
                    assert_eq!(header("x-api-key"), Some("stored-secret"));
                    (200, r#"{"data":[]}"#)
                }
                "/remote/models" => {
                    assert_eq!(header("Authorization"), Some("Bearer env-secret"));
                    (401, "env-secret")
                }
                "/limited/v1beta/models" => (429, "too many requests"),
                "/dated/models" => (429, ""),
                "/catalogue/models" => (200, r#"[{"id":"suspended"}]"#),
                "/invalid/models" => (200, r#"{"error":{"message":"invalid API key"}}"#),
                path => panic!("{path}"),
            };
            let retry = if req.url() == "/dated/models" {
                "Thu, 01 Jan 2099 00:00:00 GMT"
            } else {
                "60"
            };
            let response = tiny_http::Response::from_string(body)
                .with_status_code(code)
                .with_header(tiny_http::Header::from_bytes("Retry-After", retry).unwrap());
            req.respond(response).unwrap();
        }
    });
    let out = env
        .std_cmd(&env.repo)
        .env("TEST_DOCTOR_KEY", "env-secret")
        .arg("doctor")
        .output()
        .unwrap();
    assert!(!String::from_utf8_lossy(&out.stdout).contains("-secret"));
    let report = serde_json::from_slice(&out.stdout).unwrap();
    for name in ["local", "stored"] {
        assert_eq!(doctor_engine(&report, name)["ok"], true);
    }
    assert!(
        doctor_engine(&report, "remote")["fix"]
            .as_str()
            .unwrap()
            .contains("hall engines key set remote")
    );
    assert_eq!(doctor_engine(&report, "down")["ok"], false);
    assert_eq!(doctor_engine(&report, "invalid")["ok"], false);
    let limited = doctor_engine(&report, "limited");
    let dated = doctor_engine(&report, "dated");
    assert_eq!(dated["ok"], false);
    for field in ["detail", "fix"] {
        assert!(
            dated[field]
                .as_str()
                .unwrap()
                .contains("2099-01-01T00:00:00Z")
        );
    }
    assert_eq!(doctor_engine(&report, "catalogue")["ok"], true);
    assert_eq!(limited["ok"], false);
    assert!(
        limited["detail"]
            .as_str()
            .unwrap()
            .contains("rate-limited until")
    );
    handle.join().unwrap();
}

/// Sign-in that can't be told isn't a failure: the credential may be in the
/// environment or the OS keychain, or the CLI has no status command.
#[cfg(unix)]
#[test]
fn doctor_engines_pass_when_sign_in_cannot_be_told() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::initialized();
    let stub = env.root.join("stub");
    fs::write(
        &stub,
        r#"#!/bin/sh
case "$*" in
  --version) echo v1 ;;
  "login --status") echo "flags provided but not defined: -status" >&2; exit 2 ;;
  *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        env.repo.join(".hallmark.toml"),
        "[engines]\nfallback = [\"gemini:m\", \"opencode:m\", \"antigravity:m\"]\n",
    )
    .unwrap();
    let home = env.root.join("empty-home");
    let out = env
        .std_cmd(&env.repo)
        .env("HALL_CLAUDE", env.root.join("absent"))
        .env("HALL_GEMINI", &stub)
        .env("HALL_OPENCODE", &stub)
        .env("HALL_ANTIGRAVITY", &stub)
        .env("HOME", &home)
        .env("XDG_DATA_HOME", &home)
        .env("OPENAI_API_KEY", "env-secret")
        .env_remove("GEMINI_API_KEY")
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    let report = serde_json::from_slice(&out.stdout).unwrap();
    for name in ["gemini", "opencode", "antigravity"] {
        let row = doctor_engine(&report, name);
        assert_eq!(row["ok"], true, "{row}");
        assert!(row["detail"].as_str().unwrap().contains("can't tell"));
    }
}

/// Doctor asks for a key only when a run would, and reads each provider's own
/// way of saying that a key is bad, spent, suspended or limited.
#[cfg(unix)]
#[test]
fn doctor_engine_api_reads_provider_errors_and_key_needs() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};
    const BAD_KEY: &str = r#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}"#;
    const BUSY: &str = r#"{"error":{"code":429,"message":"You exceeded your current quota, please check your plan and billing details.","status":"RESOURCE_EXHAUSTED","details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"37s"}]}}"#;
    let env = Env::initialized();
    let v4 = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let port = v4.server_addr().to_ip().unwrap().port();
    let v6 = tiny_http::Server::http("[::1]:0").unwrap();
    let port6 = v6.server_addr().to_ip().unwrap().port();
    let base = format!("http://127.0.0.1:{port}");
    // 0.0.0.0 reaches this machine without counting as loopback.
    let mut toml = format!(
        r#"[engines.providers.lan]
base_url = "http://0.0.0.0:{port}/lan"
[engines.providers.six]
base_url = "http://[::1]:{port6}/six"
api_key_env = "TEST_DOCTOR_UNSET"
[engines.providers.openrouter]
base_url = "{base}/openrouter"
api_key_env = "TEST_DOCTOR_KEY"
[engines.providers.badgoogle]
base_url = "{base}/badgoogle"
kind = "gemini"
[engines.providers.busygoogle]
base_url = "{base}/busygoogle"
kind = "gemini"
"#
    );
    for name in ["unpaid", "quota", "banned"] {
        toml.push_str(&format!(
            "[engines.providers.{name}]\nbase_url = \"{base}/{name}\"\n"
        ));
    }
    fs::write(env.repo.join(".hallmark.toml"), toml).unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    // What OpenRouter's key endpoint answers.
    let key_reply = Arc::new(AtomicU8::new(0));
    let serve = |server: tiny_http::Server| {
        let (stop, key_reply) = (stop.clone(), key_reply.clone());
        std::thread::spawn(move || {
            while !stop.load(SeqCst) {
                let wait = std::time::Duration::from_millis(50);
                let Ok(Some(req)) = server.recv_timeout(wait) else {
                    continue;
                };
                let (code, body) = match req.url() {
                    "/lan/models" | "/six/models" | "/openrouter/models" => (200, r#"{"data":[]}"#),
                    "/openrouter/key" => match key_reply.load(SeqCst) {
                        0 => (401, r#"{"error":{"message":"No auth"}}"#),
                        1 => (200, r#"{"data":{"limit":5,"limit_remaining":0}}"#),
                        2 => (200, r#"{"data":{"limit":null,"limit_remaining":null}}"#),
                        _ => (200, r#"{"data":{"limit":5,"limit_remaining":2.5}}"#),
                    },
                    "/openrouter/v1/models" => (200, r#"{"data":[]}"#),
                    "/badgoogle/v1beta/models" => (400, BAD_KEY),
                    "/busygoogle/v1beta/models" => (429, BUSY),
                    "/unpaid/models" => (402, "{}"),
                    "/quota/models" => (429, r#"{"error":{"code":"insufficient_quota"}}"#),
                    "/banned/models" => (
                        403,
                        r#"{"error":{"message":"Your account has been suspended."}}"#,
                    ),
                    _ => (404, "{}"),
                };
                let response = tiny_http::Response::from_string(body).with_status_code(code);
                req.respond(response).unwrap();
            }
        })
    };
    let threads = [serve(v4), serve(v6)];
    let run = || {
        let mut cmd = env.std_cmd(&env.repo);
        for var in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
            cmd.env_remove(var).env_remove(var.to_ascii_lowercase());
        }
        let out = cmd
            .env("HALL_CLAUDE", env.root.join("absent"))
            .env("TEST_DOCTOR_KEY", "env-secret")
            .env_remove("TEST_DOCTOR_UNSET")
            .args(["doctor", "--json"])
            .output()
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    let report = run();
    key_reply.store(1, SeqCst);
    let empty = run();
    key_reply.store(2, SeqCst);
    let unlimited = run();
    key_reply.store(3, SeqCst);
    let funded = run();
    // The Anthropic kind asks for a model list, whatever the provider's name.
    fs::write(
        env.repo.join(".hallmark.toml"),
        format!(
            "[engines.providers.openrouter]\nbase_url = \"{base}/openrouter\"\nkind = \"anthropic\"\napi_key_env = \"TEST_DOCTOR_KEY\"\n"
        ),
    )
    .unwrap();
    let anthropic = run();
    stop.store(true, SeqCst);
    for t in threads {
        t.join().unwrap();
    }

    for name in ["lan", "six"] {
        let row = doctor_engine(&report, name);
        assert_eq!(row["ok"], true, "{row}");
        let detail = row["detail"].as_str().unwrap();
        assert!(
            detail.contains("Provider reachable without a key."),
            "{row}"
        );
    }
    for report in [&unlimited, &funded, &anthropic] {
        let row = doctor_engine(report, "openrouter");
        assert_eq!(row["ok"], true, "{row}");
    }
    for (name, detail, fix) in [
        ("openrouter", "rejected", "hall engines key set openrouter"),
        ("badgoogle", "rejected", "hall engines key set badgoogle"),
        ("busygoogle", "rate-limited until", "wait until"),
        ("unpaid", "credits exhausted", "add credits"),
        ("quota", "credits exhausted", "add credits"),
        ("banned", "account suspended", "restore the account"),
    ] {
        let row = doctor_engine(&report, name);
        assert_eq!(row["ok"], false, "{row}");
        assert!(row["detail"].as_str().unwrap().contains(detail), "{row}");
        assert!(row["fix"].as_str().unwrap().contains(fix), "{row}");
    }
    let row = doctor_engine(&empty, "openrouter");
    assert!(
        row["detail"]
            .as_str()
            .unwrap()
            .contains("credits exhausted"),
        "{row}"
    );
}

#[test]
fn engines_list_and_key_management_work_and_mask_secrets() {
    let env = Env::initialized();

    let r = env.hall(&env.repo, &["engines"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let engines = r.json["engines"].as_array().unwrap();
    for expected in [
        "claude",
        "antigravity",
        "codex",
        "gemini",
        "opencode",
        "openai",
        "openrouter",
        "ollama",
    ] {
        assert!(
            engines.iter().any(|e| e["name"] == expected),
            "missing engine {expected}: {}",
            r.stdout
        );
    }

    let set = env.hall(
        &env.repo,
        &[
            "engines",
            "key",
            "set",
            "openrouter",
            "--value",
            "sk-or-v1-secret-1234567890",
        ],
    );
    assert_eq!(set.code, 0, "{}", set.stdout);
    assert!(
        !set.stdout.contains("sk-or-v1-secret-1234567890"),
        "raw key leaked"
    );
    assert!(set.stdout.contains("sk-o…7890"), "{}", set.stdout);

    let list = env.hall(&env.repo, &["engines", "key", "list"]);
    assert_eq!(list.code, 0, "{}", list.stdout);
    assert!(!list.stdout.contains("sk-or-v1-secret-1234567890"));
    assert!(
        list.json["keys"]
            .as_array()
            .unwrap()
            .iter()
            .any(|k| k["provider"] == "openrouter" && k["source"] == "store")
    );

    let unset = env.hall(&env.repo, &["engines", "key", "unset", "openrouter"]);
    assert_eq!(unset.code, 0, "{}", unset.stdout);
    let after = env.hall(&env.repo, &["engines", "key", "list"]);
    assert!(after.json["keys"].as_array().is_none_or(|a| {
        !a.iter()
            .any(|k| k["provider"] == "openrouter" && k["source"] == "store")
    }));
}

#[test]
fn explain_previews_resolved_role_routing_and_prompt() {
    let env = Env::initialized();
    fs::write(
        env.repo.join(".hallmark.toml"),
        r#"
base = "main"
gates = ["git --version"]

[engines]
vendor = "google"
fallback = ["openai:gpt-5"]

[roles.review]
engine = "codex"
model = "gpt-5"
effort = "high"
timeout = "15m"
"#,
    )
    .unwrap();

    let r = env.hall(&env.repo, &["explain", "reviewer", "--prompt"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["engine"], "codex");
    assert_eq!(r.json["model"], "gpt-5");
    assert_eq!(r.json["effort"], "high");
    assert_eq!(r.json["timeout_secs"], 900);
    assert_eq!(r.json["access"], "read");
    assert!(
        r.json["system_prompt"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
    );

    // Override engine/model on the CLI without editing config.
    let ov = env.hall(
        &env.repo,
        &[
            "explain",
            "librarian",
            "--model",
            "openrouter:deepseek/deepseek-r1",
        ],
    );
    assert_eq!(ov.code, 0, "{}", ov.stdout);
    assert_eq!(ov.json["engine"], "openrouter");
    assert_eq!(ov.json["model"], "deepseek/deepseek-r1");
}

#[test]
fn setup_harnesses_and_mcp_server_work() {
    let env = Env::initialized();

    let agy = env.hall(&env.repo, &["setup", "antigravity"]);
    assert_eq!(agy.code, 0, "{}", agy.stdout);
    let agy_hooks = env
        .root
        .join("engines/.gemini/config/plugins/hallmark/hooks.json");
    assert!(agy_hooks.is_file());
    assert!(
        fs::read_to_string(&agy_hooks)
            .unwrap()
            .contains("hook pre-tool-use")
    );

    let mcp_setup = env.hall(&env.repo, &["setup", "mcp"]);
    assert_eq!(mcp_setup.code, 0, "{}", mcp_setup.stdout);
    let mcp_json = env.repo.join(".mcp.json");
    assert!(mcp_json.is_file());
    assert!(fs::read_to_string(&mcp_json).unwrap().contains("\"mcp\""));

    let list = env.hall(&env.repo, &["mcp", "--list"]);
    assert_eq!(list.code, 0, "{}", list.stdout);
    assert!(
        list.json["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "hall_status")
    );

    // Drive `hall mcp` over real stdio JSON-RPC.
    let mut child = env
        .std_cmd(&env.repo)
        .args(["mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{}}}}"#
        )
        .unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"hall_status","arguments":{{}}}}}}"#
        )
        .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<serde_json::Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2, "{stdout}");
    assert_eq!(lines[0]["result"]["serverInfo"]["name"], "hallmark");
    assert_eq!(lines[1]["result"]["isError"], false);
}

#[test]
fn git_hooks_install_respect_managers_and_gate_commits_and_pushes() {
    let env = Env::initialized();

    // Hook manager detection: husky keeps core.hooksPath untouched.
    let husky = env.repo.join(".husky");
    fs::create_dir(&husky).unwrap();
    let r = env.hall(&env.repo, &["setup", "git-hooks"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(r.stdout.contains("husky"), "{}", r.stdout);
    fs::remove_dir(&husky).unwrap();

    // Plain repo installs stubs and sets core.hooksPath.
    let r = env.hall(&env.repo, &["setup", "git-hooks"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["target"], "git-hooks");

    // Pre-commit blocks non-free code edits outside an item's worktree.
    fs::write(env.repo.join("app.rs"), "fn main() {}\n").unwrap();
    git(&env.repo, &["add", "app.rs"]);
    let gate = env.hall(&env.repo, &["hook", "git-pre-commit"]);
    assert_eq!(gate.code, 5, "expected GATE_DENIED: {}", gate.stdout);
    assert_eq!(gate.json["error"]["code"], "GATE_DENIED");
    git(&env.repo, &["reset", "-q", "HEAD", "app.rs"]);
    fs::remove_file(env.repo.join("app.rs")).unwrap();

    // Create an item; git-post-commit records commits and git-pre-push blocks unhallmarked pushes.
    let new = env.hall(&env.repo, &["new", "--no-split", "--title", "Add feature"]);
    assert_eq!(new.code, 0, "{}", new.stdout);
    let id = new.json["id"].as_str().unwrap().to_string();
    let wt = std::path::PathBuf::from(new.json["worktree"].as_str().unwrap());
    let branch = new.json["branch"].as_str().unwrap().to_string();

    fs::write(wt.join("feat.rs"), "pub fn f() {}\n").unwrap();
    git(&wt, &["add", "feat.rs"]);
    // Commit with --no-verify so the hook is tested directly via `hall hook` below.
    git(&wt, &["commit", "-q", "--no-verify", "-m", "add feat"]);
    let sha = String::from_utf8_lossy(
        &std::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&wt)
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string();

    let post = env.hall(&wt, &["hook", "git-post-commit"]);
    assert_eq!(post.code, 0, "{}", post.stdout);
    let log = env.hall(&wt, &["log", &id, "--kind", "commit"]);
    assert_eq!(log.code, 0, "{}", log.stdout);
    assert!(log.stdout.contains(&sha), "{}", log.stdout);

    // Pre-push refuses unhallmarked commit on item branch.
    let mut pre_push = env
        .std_cmd(&wt)
        .args(["hook", "git-pre-push"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        pre_push.stdin.take().unwrap(),
        "refs/heads/{branch} {sha} refs/heads/{branch} 0000000000000000000000000000000000000000"
    )
    .unwrap();
    let out = pre_push.wait_with_output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(5),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn antigravity_pre_tool_use_hook_denies_with_agy_format() {
    let env = Env::initialized();
    let mut child = env
        .std_cmd(&env.repo)
        .args(["hook", "pre-tool-use"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let payload = serde_json::json!({
        "hookEventName": "PreToolUse",
        "conversationId": "agy-conv-1",
        "cwd": env.repo.to_string_lossy(),
        "toolCall": {
            "name": "write_file",
            "args": { "Path": env.repo.join("src/main.rs").to_string_lossy() }
        }
    });
    write!(child.stdin.take().unwrap(), "{payload}").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["decision"], "deny", "{v}");
    assert!(v["reason"].as_str().is_some_and(|r| r.contains("NO_ITEM")));
}

#[test]
fn doctor_factory_audits_nine_rows_and_detects_plaintext_secrets() {
    let env = Env::initialized();
    fs::write(
        env.repo.join(".hallmark.toml"),
        "base = \"main\"\ngates = [\"git --version\"]\n",
    )
    .unwrap();
    git(&env.repo, &["add", ".hallmark.toml"]);
    git(&env.repo, &["commit", "-q", "-m", "add gate"]);

    let r = env.hall(&env.repo, &["doctor", "--factory", "--fresh-copy"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let factory = &r.json["factory"];
    assert_eq!(factory["total"], 9, "{}", r.stdout);
    assert_eq!(factory["ready"], true, "{}", r.stdout);
    let rows = factory["rows"].as_array().unwrap();
    let fresh = rows.iter().find(|x| x["row"] == "fresh-copy").unwrap();
    assert_eq!(fresh["status"], "pass", "{fresh}");

    // Turning capture.mode off makes `safety` fail with the capture.mode hint (not sandbox.mode).
    fs::write(
        env.repo.join(".hallmark.toml"),
        "base = \"main\"\ngates = [\"git --version\"]\n[capture]\nmode = \"off\"\n",
    )
    .unwrap();
    let off = env.hall(&env.repo, &["doctor", "--factory"]);
    let safety = off.json["factory"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["row"] == "safety")
        .unwrap();
    assert_eq!(safety["status"], "fail", "{safety}");
    assert_eq!(
        safety["fix"], "hall config set capture.mode gate",
        "{safety}"
    );

    // Plant a plain-text API key in .mcp.json and verify `tools` row fails.
    fs::write(
        env.repo.join(".mcp.json"),
        r#"{"mcpServers":{"x":{"env":{"KEY":"sk-ant-leaked-secret-value"}}}}"#,
    )
    .unwrap();
    let bad = env.hall(&env.repo, &["doctor", "--factory"]);
    let tools = bad.json["factory"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["row"] == "tools")
        .unwrap();
    assert_eq!(tools["status"], "fail", "{tools}");
    assert_eq!(bad.json["factory"]["ready"], false);
}

#[test]
fn cross_provider_fallback_retries_on_another_engine_when_rate_limited() {
    let env = Env::initialized();
    fs::write(
        env.repo.join(".hallmark.toml"),
        r#"
base = "main"
gates = ["git --version"]

[notify]
desktop = false

[engines]
fallback = ["antigravity:gemini-4-carbon-high"]
"#,
    )
    .unwrap();
    git(&env.repo, &["add", ".hallmark.toml"]);
    git(&env.repo, &["commit", "-q", "-m", "add fallback"]);

    let new = env.hall(
        &env.repo,
        &["new", "--no-split", "--title", "Fallback test"],
    );
    assert_eq!(new.code, 0, "{}", new.stdout);
    let id = new.json["id"].as_str().unwrap().to_string();
    let wt = std::path::PathBuf::from(new.json["worktree"].as_str().unwrap());

    fs::write(wt.join("ok.txt"), "hello\n").unwrap();
    git(&wt, &["add", "ok.txt"]);
    git(&wt, &["commit", "-q", "-m", "add ok.txt"]);
    let ready = env.hall(&wt, &["ready", &id]);
    assert_eq!(ready.code, 0, "{}", ready.stdout);

    // First reviewer run hits Claude rate limit (with partial usage); cross-provider
    // fallback retries on antigravity:gemini-4-carbon-high and approves.
    let script = env.script(serde_json::json!([
        {"role": "reviewer", "fail": "rate_limit", "cost_usd": 0.02},
        {
            "role": "reviewer",
            "model": "gemini-4-carbon-high",
            "cost_usd": 0.05,
            "structured": {
                "summary": "Approved by fallback engine.",
                "findings": []
            }
        }
    ]));
    // Pass 1 runs checks (checks -> review); Pass 2 runs the review with fallback (review -> hallmarked).
    for _ in 0..2 {
        let run = env.hall_fake(
            &env.repo,
            &script,
            &["daemon", "run", "--once", "--only", "assayer"],
        );
        assert_eq!(run.code, 0, "{}", run.stdout);
    }

    let status = env.hall(&env.repo, &["status", &id]);
    assert_eq!(status.code, 0, "{}", status.stdout);
    assert_eq!(status.json["state"], "hallmarked", "{}", status.stdout);

    assert!(!env.root.join("notify.log").exists());
    let hud = env.hall(&env.repo, &["hud", "--lines", "150"]);
    assert!(
        hud.json["live"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| { line.as_str().unwrap().contains("Engine changed:") })
    );

    // Inspect recorded runner calls: first on claude (engine omitted), second on antigravity.
    let calls = fs::read_to_string(script.with_extension("calls.jsonl")).unwrap();
    let reqs: Vec<serde_json::Value> = calls
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(reqs.len(), 2, "{calls}");
    assert!(reqs[0].get("engine").is_none());
    assert_eq!(reqs[1]["engine"], "antigravity");
    assert_eq!(reqs[1]["model"], "gemini-4-carbon-high");

    // Both the failed first attempt and the fallback attempt must record usage.
    let usage_events = crate::c_support::events(&env, &id, "usage");
    assert_eq!(
        usage_events.len(),
        2,
        "expected usage for both attempts: {usage_events:?}"
    );
}

#[test]
fn same_engine_fallback_does_not_retry_rate_limit() {
    let env = Env::initialized();
    fs::write(
        env.repo.join(".hallmark.toml"),
        r#"
base = "main"
gates = ["git --version"]

[engines]
fallback = ["claude:sonnet"]
"#,
    )
    .unwrap();
    git(&env.repo, &["add", ".hallmark.toml"]);
    git(&env.repo, &["commit", "-q", "-m", "same engine fallback"]);

    let new = env.hall(&env.repo, &["new", "--no-split", "--title", "Same engine"]);
    let id = new.json["id"].as_str().unwrap().to_string();
    let wt = std::path::PathBuf::from(new.json["worktree"].as_str().unwrap());
    fs::write(wt.join("ok.txt"), "hello\n").unwrap();
    git(&wt, &["add", "ok.txt"]);
    git(&wt, &["commit", "-q", "-m", "add ok.txt"]);
    assert_eq!(env.hall(&wt, &["ready", &id]).code, 0);

    let script = env.script(serde_json::json!([
        {"role": "reviewer", "fail": "rate_limit"},
        {
            "role": "reviewer",
            "structured": {"summary": "Should not be reached", "findings": []}
        }
    ]));
    for _ in 0..2 {
        let _ = env.hall_fake(
            &env.repo,
            &script,
            &["daemon", "run", "--once", "--only", "assayer"],
        );
    }
    let log = fs::read_to_string(env.root.join("notify.log")).unwrap();
    assert!(
        log.contains("Engines exhausted:") && !log.contains("changed:"),
        "{log}"
    );
    let calls = fs::read_to_string(script.with_extension("calls.jsonl")).unwrap();
    let reqs: Vec<serde_json::Value> = calls
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        reqs.len(),
        1,
        "must not retry same engine on rate limit: {calls}"
    );
}

#[test]
fn non_claude_role_routing_covers_intake_review_verifier_and_lease_ttl() {
    let env = Env::initialized();
    fs::write(
        env.repo.join(".hallmark.toml"),
        r#"
base = "main"
gates = ["git --version"]
verify = "antigravity:gemini-4-carbon-low"

[roles.intake]
engine = "codex"
model = "gpt-5"

[roles.review]
engine = "codex"
model = "gpt-5"
effort = "high"
timeout = "45m"
"#,
    )
    .unwrap();
    git(&env.repo, &["add", ".hallmark.toml"]);
    git(
        &env.repo,
        &["commit", "-q", "-m", "configure non-claude roles"],
    );

    // Lease TTL reflects [roles.review] timeout (45m = 2700s + verify 600s + 600s buffer).
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    assert_eq!(
        hallmark::assayer::lease_ttl_for(&repo.config).as_secs(),
        2700 + 600 + 600
    );

    // Intake runs on codex:gpt-5 even though HALL_CLAUDE points to a missing binary.
    let intake_script = env.script(serde_json::json!([
        {
            "role": "intake",
            "model": "gpt-5",
            "structured": {
                "title": "Add rate limiting",
                "criteria": ["Limit requests per client"],
                "priority": "now"
            }
        },
        {
            "role": "intake",
            "model": "gpt-5",
            "structured": {
                "decision": "new",
                "reason": "Self-contained feature"
            }
        }
    ]));
    let new = env.hall_fake(&env.repo, &intake_script, &["new", "Add rate limiting"]);
    assert_eq!(new.code, 0, "{}", new.stdout);
    let id = new.json["id"].as_str().unwrap().to_string();
    let wt = std::path::PathBuf::from(new.json["worktree"].as_str().unwrap());

    let intake_calls = env.fake_calls();
    assert_eq!(intake_calls.len(), 2, "{intake_calls:?}");
    for c in &intake_calls {
        assert_eq!(c["engine"], "codex", "{c}");
        assert_eq!(c["model"], "gpt-5", "{c}");
    }

    // Review runs on codex:gpt-5 with effort=high (diff > MEDIUM_LINES so risk scaling
    // uses the configured default effort), then verifier runs on antigravity:gemini-4-carbon-low.
    let body: String = (0..110)
        .map(|i| format!("pub fn limit_{i}() {{}}\n"))
        .collect();
    fs::write(wt.join("limit.rs"), body).unwrap();
    git(&wt, &["add", "limit.rs"]);
    git(&wt, &["commit", "-q", "-m", "add limit"]);
    assert_eq!(env.hall(&wt, &["ready", &id]).code, 0);

    let review_script = env.script(serde_json::json!([
        {
            "role": "reviewer",
            "model": "gpt-5",
            "structured": {
                "summary": "Found one blocker.",
                "findings": [{
                    "lens": "correctness",
                    "severity": "blocker",
                    "file": "limit.rs",
                    "line": 1,
                    "title": "Missing cap",
                    "scenario": "unbounded",
                    "fix": "enforce cap"
                }]
            }
        },
        {
            "role": "verifier",
            "model": "gemini-4-carbon-low",
            "structured": {
                "rulings": [{"index": 1, "real": true, "reason": "Confirmed"}]
            }
        }
    ]));
    // Clear previous calls log before running assayer.
    let _ = fs::remove_file(review_script.with_extension("calls.jsonl"));
    for _ in 0..2 {
        let run = env.hall_fake(
            &env.repo,
            &review_script,
            &["daemon", "run", "--once", "--only", "assayer"],
        );
        assert_eq!(run.code, 0, "{}", run.stdout);
    }

    let review_calls = env.fake_calls();
    assert_eq!(review_calls.len(), 2, "{review_calls:?}");
    assert_eq!(review_calls[0]["role"], "reviewer");
    assert_eq!(review_calls[0]["engine"], "codex");
    assert_eq!(review_calls[0]["model"], "gpt-5");
    assert_eq!(review_calls[0]["effort"], "high");
    assert_eq!(review_calls[0]["timeout_secs"], 2700);
    assert_eq!(review_calls[1]["role"], "verifier");
    assert_eq!(review_calls[1]["engine"], "antigravity");
    assert_eq!(review_calls[1]["model"], "gemini-4-carbon-low");
}

#[test]
fn eval_engine_model_overrides_forward_to_runner_and_pm_role_rejects_them() {
    let env = Env::initialized();

    // --role pm rejects --engine and --model with USAGE (exit 2).
    let bad = env.hall(&env.repo, &["eval", "--role", "pm", "--engine", "codex"]);
    assert_eq!(bad.code, 2, "{}", bad.stdout);
    assert_eq!(bad.json["error"]["code"], "USAGE");
    let bad_m = env.hall(&env.repo, &["eval", "--role", "pm", "--model", "gpt-5"]);
    assert_eq!(bad_m.code, 2, "{}", bad_m.stdout);
    assert_eq!(bad_m.json["error"]["code"], "USAGE");

    // Set up a reverted hallmarked item and replay with --engine codex --model gpt-5.
    let (id, _, sha) = crate::c_support::hallmarked_item(&env, "Retry webhooks");
    let url = "https://github.com/acme/app/pull/99";
    crate::c_support::append(
        &env,
        &id,
        "shipper",
        hallmark::event::Body::Shipped {
            sha: sha.clone(),
            pr_url: Some(url.into()),
        },
    );
    crate::c_support::append(
        &env,
        &id,
        "delivery",
        hallmark::event::Body::Delivered {
            pr_url: url.into(),
            outcome: "merged".into(),
        },
    );
    let landed = crate::common::commit_file(&env.repo, "retry.rs", "fn retry() {}\n");
    let revert = crate::common::commit_file(&env.repo, "retry.rs", "");
    crate::c_support::append(
        &env,
        &id,
        "reverts",
        hallmark::event::Body::Reverted {
            pr_url: url.into(),
            base: "main".into(),
            sha: landed,
            revert_sha: revert,
            subject: "Revert".into(),
        },
    );
    assert_eq!(env.hall(&env.repo, &["reindex"]).code, 0);

    let script = env.script(serde_json::json!([{
        "role": "eval",
        "model": "gpt-5",
        "structured": {"summary": "OK", "findings": [], "prior": [], "learnings": []}
    }]));
    let r = env.hall_fake(
        &env.repo,
        &script,
        &["eval", "--engine", "codex", "--model", "gpt-5", &id],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let calls = env.fake_calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0]["engine"], "codex");
    assert_eq!(calls[0]["model"], "gpt-5");
}

#[test]
fn git_hooks_dedup_commits_block_head_refspec_allow_hallmarked_and_fail_open_on_corrupt_index() {
    let env = Env::initialized();
    let new = env.hall(
        &env.repo,
        &["new", "--no-split", "--title", "Hook edge cases"],
    );
    assert_eq!(new.code, 0, "{}", new.stdout);
    let id = new.json["id"].as_str().unwrap().to_string();
    let wt = std::path::PathBuf::from(new.json["worktree"].as_str().unwrap());
    let branch = new.json["branch"].as_str().unwrap().to_string();

    fs::write(wt.join("f.rs"), "pub fn x() {}\n").unwrap();
    git(&wt, &["add", "f.rs"]);
    git(&wt, &["commit", "-q", "--no-verify", "-m", "commit f"]);
    let sha = String::from_utf8_lossy(
        &std::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&wt)
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string();

    // Post-commit deduplicates repeated invocations for the same SHA.
    assert_eq!(env.hall(&wt, &["hook", "git-post-commit"]).code, 0);
    assert_eq!(env.hall(&wt, &["hook", "git-post-commit"]).code, 0);
    assert_eq!(crate::c_support::events(&env, &id, "commit").len(), 1);

    // Pre-push blocks `HEAD:refs/heads/<branch>` even when run from main checkout.
    let run_pre_push = |dir: &std::path::Path, stdin_line: &str| {
        let mut child = env
            .std_cmd(dir)
            .args(["hook", "git-pre-push"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(child.stdin.take().unwrap(), "{stdin_line}").unwrap();
        child.wait_with_output().unwrap()
    };
    let bypass = run_pre_push(
        &env.repo,
        &format!("HEAD {sha} refs/heads/{branch} 0000000000000000000000000000000000000000"),
    );
    assert_eq!(
        bypass.status.code(),
        Some(5),
        "HEAD:refs/heads/<branch> must be denied: {}",
        String::from_utf8_lossy(&bypass.stdout)
    );

    // Pre-push also blocks `HEAD:refs/heads/sneaky` when run from inside the item's worktree.
    let sneaky = run_pre_push(
        &wt,
        &format!("HEAD {sha} refs/heads/sneaky 0000000000000000000000000000000000000000"),
    );
    assert_eq!(
        sneaky.status.code(),
        Some(5),
        "HEAD from item worktree must be denied: {}",
        String::from_utf8_lossy(&sneaky.stdout)
    );

    // Once hallmarked, pre-push allows the verified commit (exit 0).
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    hallmark::stamp::strike(
        &repo,
        id.parse().unwrap(),
        &sha,
        1,
        Some("claude-opus-5-5".into()),
        "assayer",
        crate::c_support::counts(0, 0, 0, 0),
    )
    .unwrap();
    let allowed = run_pre_push(
        &wt,
        &format!(
            "refs/heads/{branch} {sha} refs/heads/{branch} 0000000000000000000000000000000000000000"
        ),
    );
    assert_eq!(
        allowed.status.code(),
        Some(0),
        "hallmarked commit should pass pre-push: {}",
        String::from_utf8_lossy(&allowed.stdout)
    );

    // Corrupt index.sqlite causes git hooks to fail open (exit 0) and log to hook-errors.log.
    let idx = repo.hall.root.join("index.sqlite");
    fs::write(&idx, b"not a sqlite database").unwrap();
    let open = env.hall(&env.repo, &["hook", "git-pre-commit"]);
    assert_eq!(open.code, 0, "git hook must fail open: {}", open.stdout);
    let err_log = fs::read_to_string(repo.hall.root.join("hook-errors.log")).unwrap_or_default();
    assert!(
        err_log.contains("git-pre-commit"),
        "expected hook error logged: {err_log}"
    );
}

#[cfg(unix)]
#[test]
fn chained_pre_push_hook_receives_full_stdin() {
    use std::os::unix::fs::PermissionsExt;

    let env = Env::initialized();
    let captured = env.root.join("chained-stdin.txt");
    let orig_hook = env.repo.join(".git/hooks/pre-push");
    fs::create_dir_all(orig_hook.parent().unwrap()).unwrap();
    fs::write(
        &orig_hook,
        format!("#!/bin/sh\ncat > '{}'\n", captured.display()),
    )
    .unwrap();
    fs::set_permissions(&orig_hook, fs::Permissions::from_mode(0o755)).unwrap();

    let r = env.hall(&env.repo, &["setup", "git-hooks"]);
    assert_eq!(r.code, 0, "{}", r.stdout);

    let wrapper = env.repo.join(".git/hallmark/hooks/pre-push");
    assert!(wrapper.is_file());
    let sample = "refs/heads/main 1111111111111111111111111111111111111111 refs/heads/main 0000000000000000000000000000000000000000\n";
    let mut child = std::process::Command::new(&wrapper)
        .current_dir(&env.repo)
        .env("HALL_HOME", &env.home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(sample.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "wrapper failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(fs::read_to_string(&captured).unwrap(), sample);
}

#[test]
fn init_with_git_hooks_and_dual_instruction_files_and_antigravity_merge() {
    let env = Env::new();
    fs::write(env.repo.join("CLAUDE.md"), "# Claude instructions\n").unwrap();
    fs::write(env.repo.join("AGENTS.md"), "# Agent instructions\n").unwrap();

    let r = env.hall(&env.repo, &["init", "--defaults", "--git-hooks"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["git_hooks"]["mode"], "hallmark", "{}", r.stdout);
    assert!(
        fs::read_to_string(env.repo.join("CLAUDE.md"))
            .unwrap()
            .contains("hallmark:start")
    );
    assert!(
        fs::read_to_string(env.repo.join("AGENTS.md"))
            .unwrap()
            .contains("hallmark:start")
    );

    // setup antigravity takes the hooks an older hall left in
    // .agents/hooks.json out of it (ADR 0108), and keeps yours.
    let agy_hooks = env.repo.join(".agents/hooks.json");
    fs::create_dir_all(agy_hooks.parent().unwrap()).unwrap();
    fs::write(
        &agy_hooks,
        r#"{"hooks":{"PreToolUse":[{"command":"custom-guard"},{"command":"/old/hall hook pre-tool-use"}],"Stop":[{"command":"/old/hall hook stop"}]}}"#,
    )
    .unwrap();
    assert_eq!(env.hall(&env.repo, &["setup", "antigravity"]).code, 0);
    assert_eq!(env.hall(&env.repo, &["setup", "antigravity"]).code, 0);
    let parsed: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&agy_hooks).unwrap()).unwrap();
    assert_eq!(
        parsed,
        serde_json::json!({ "hooks": { "PreToolUse": [{ "command": "custom-guard" }] } })
    );
}

#[test]
fn hud_reports_active_role_models_and_live_fallbacks() {
    let env = Env::initialized();
    fs::write(
        env.repo.join(".hallmark.toml"),
        r#"
base = "main"
gates = ["git --version"]

[engines]
fallback = ["antigravity:gemini-4-neon-high"]
"#,
    )
    .unwrap();
    git(&env.repo, &["add", ".hallmark.toml"]);
    git(&env.repo, &["commit", "-q", "-m", "add fallback"]);

    let before = env.hall(&env.repo, &["hud", "--lines", "10"]);
    assert_eq!(before.code, 0, "{}", before.stdout);
    let roles = before.json["roles"].as_array().unwrap();
    assert_eq!(roles.len(), 5, "{roles:?}");
    assert!(roles.iter().all(|r| r["status"] == "primary"));

    // Simulate Claude rate-limited in engine-limits.json: HUD switches every
    // role to the active fallback engine:model with its configured primary.
    let limits_path = env.repo.join(".git/hallmark/engine-limits.json");
    fs::write(
        &limits_path,
        r#"{"limits":{"claude":"2099-01-01T00:00:00Z"},"last":{},"exhausted":[]}"#,
    )
    .unwrap();
    let during = env.hall(&env.repo, &["hud", "--lines", "10"]);
    assert_eq!(during.code, 0, "{}", during.stdout);
    let roles = during.json["roles"].as_array().unwrap();
    for r in roles {
        assert_eq!(r["status"], "fallback", "{r}");
        assert_eq!(r["engine"], "antigravity", "{r}");
        assert_eq!(r["model"], "gemini-4-neon-high", "{r}");
        assert!(r["primary"].as_str().unwrap().starts_with("claude:"), "{r}");
        assert_eq!(r["until"], "2099-01-01T00:00:00Z", "{r}");
    }
}

#[cfg(unix)]
#[test]
fn engines_check_classifies_missing_signed_out_ready_and_hanging_clis() {
    use std::os::unix::fs::PermissionsExt;

    let env = Env::initialized();
    let bin = env.root.join("fake-engine-bin");
    fs::create_dir_all(&bin).unwrap();
    let write_stub = |name: &str, body: &str| {
        let p = bin.join(name);
        fs::write(&p, body).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        p
    };

    // Ready Claude stub.
    write_stub(
        "claude",
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "2.1.332 (Claude Code)"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then echo '{"loggedIn":true}'; exit 0; fi
exit 1
"#,
    );
    // Signed-out Codex stub.
    write_stub(
        "codex",
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "codex-cli 0.166.0"; exit 0; fi
if [ "$1" = "login" ] && [ "$2" = "status" ]; then echo "Not logged in"; exit 1; fi
exit 1
"#,
    );
    // Hanging Antigravity stub: must time out without blocking the others.
    // The limit is generous so that a loaded machine can start the healthy
    // stubs within it.
    write_stub("agy", "#!/bin/sh\nexec sleep 60\n");

    let path_env = format!("{}:/usr/bin:/bin", bin.display());
    let home = env.root.join("fake-home");
    let run_check = |args: &[&str]| {
        let out = env
            .std_cmd(&env.repo)
            .args(args)
            .env("PATH", &path_env)
            .env("HOME", &home)
            .env("HALL_ENGINE_CHECK_MS", "30000")
            .env_remove("XDG_DATA_HOME")
            .env_remove("HALL_CLAUDE")
            .env_remove("HALL_ANTIGRAVITY")
            .env_remove("HALL_CODEX")
            .env_remove("HALL_GEMINI")
            .env_remove("HALL_OPENCODE")
            .env_remove("GEMINI_API_KEY")
            .output()
            .unwrap();
        (
            out.status.code().unwrap_or(-1),
            serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap_or_default(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };

    let (code, json, raw) = run_check(&["engines", "check"]);
    assert_eq!(code, 0, "{raw}");
    let checks = json["checks"].as_array().unwrap();
    let find = |name: &str| {
        checks
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("missing {name} in {checks:?}"))
    };

    let claude = find("claude");
    assert_eq!(claude["state"], "ready", "{claude}");
    assert!(!claude["models"].as_array().unwrap().is_empty());
    assert!(!claude["efforts"].as_array().unwrap().is_empty());

    let codex = find("codex");
    assert_eq!(codex["state"], "signed_out", "{codex}");
    assert!(
        codex["steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["kind"] == "sign_in"),
        "{codex}"
    );

    let agy = find("antigravity");
    assert_eq!(agy["state"], "unknown", "{agy}");

    let gemini = find("gemini");
    assert_eq!(gemini["state"], "not_installed", "{gemini}");
    assert!(
        gemini["steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["kind"] == "install"),
        "{gemini}"
    );

    // Checking one engine returns only that engine; an unknown name exits 2.
    let (code, one, raw) = run_check(&["engines", "check", "codex"]);
    assert_eq!(code, 0, "{raw}");
    assert_eq!(one["checks"].as_array().unwrap().len(), 1);
    assert_eq!(one["checks"][0]["name"], "codex");

    let (code, bad, _) = run_check(&["engines", "check", "bogus"]);
    assert_eq!(code, 2, "{bad}");

    // `hall engines roles` returns all 5 roles without invoking any CLI.
    let (code, roles, raw) = run_check(&["engines", "roles"]);
    assert_eq!(code, 0, "{raw}");
    assert_eq!(roles["roles"].as_array().unwrap().len(), 5);

    let one = |name: &str| {
        let (code, json, raw) = run_check(&["engines", "check", name]);
        assert_eq!(code, 0, "{raw}");
        json["checks"][0].clone()
    };
    let state = |name: &str| one(name)["state"].as_str().unwrap().to_string();
    // A CLI that answers `--version` and then `$status` for anything else.
    let answering = |name: &str, status: &str| {
        write_stub(
            name,
            &format!(
                "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 1.0; exit 0; fi\n{status}\n"
            ),
        );
    };

    answering("codex", "echo 'Logged in using ChatGPT' >&2");
    assert_eq!(state("codex"), "ready");

    answering("agy", "echo 'Signed in as a@b.c'");
    assert_eq!(state("antigravity"), "ready");
    answering("agy", "echo 'Not signed in.'; exit 1");
    assert_eq!(state("antigravity"), "signed_out");
    for failure in [
        "network is unreachable",
        "flags provided but not defined: -status",
        "unknown flag: --status",
    ] {
        answering("agy", &format!("echo '{failure}' >&2; exit 1"));
        assert_eq!(state("antigravity"), "unknown", "{failure}");
    }

    // Without saved credentials Gemini and OpenCode can't be told.
    answering("gemini", "exit 1");
    answering("opencode", "exit 1");
    assert_eq!(state("gemini"), "unknown");
    assert_eq!(state("opencode"), "unknown");
    for file in [
        ".gemini/oauth_creds.json",
        ".local/share/opencode/auth.json",
    ] {
        let p = home.join(file);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, r#"{"token":"x"}"#).unwrap();
    }
    assert_eq!(state("gemini"), "ready");
    assert_eq!(state("opencode"), "ready");

    // Installed where hall doesn't look: say how to point hall at it.
    let elsewhere = home.join(".local/bin");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::rename(bin.join("opencode"), elsewhere.join("opencode")).unwrap();
    let found = one("opencode");
    assert_eq!(found["state"], "not_found_by_hall", "{found}");
    assert_eq!(found["steps"][0]["kind"], "configure", "{found}");

    // A configured path that is gone comes before anything to install.
    let gone = env.root.join("gone/codex").display().to_string();
    let r = env.hall(
        &env.repo,
        &["config", "set", "--user", "tools.codex", &gone],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let broken = one("codex");
    assert_eq!(broken["state"], "not_installed", "{broken}");
    assert_eq!(
        broken["steps"][0]["command"], "hall config unset --user tools.codex",
        "{broken}"
    );
    assert_eq!(broken["steps"][1]["kind"], "install", "{broken}");
    let out = env
        .std_cmd(&env.repo)
        .args(["engines", "check", "codex"])
        .env("HALL_CODEX", &gone)
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let step = &json["checks"][0]["steps"][0];
    assert_eq!(step["command"], "unset HALL_CODEX", "{json}");
}

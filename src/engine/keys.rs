//! Secure API key management for direct API engines (ADR 0078).
//!
//! Keys are resolved in order:
//! 1. Provider's configured environment variable (e.g. `OPENAI_API_KEY`).
//! 2. Local user key store `<user data dir>/hallmark/keys.json` (mode `0600` on Unix).
//!
//! Keys are never stored in `.hallmark.toml`, never written to the journal, and
//! never printed in full by any `hall` command.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use crate::config::ApiProvider;
use crate::error::{ErrorCode, HallError, Result};

/// Path to the local user key store.
pub fn store_path() -> PathBuf {
    crate::repo::user_dir().join("keys.json")
}

/// Loads stored keys from disk (empty when the file does not exist).
pub fn load_all() -> Result<BTreeMap<String, String>> {
    let p = store_path();
    match fs::read_to_string(&p) {
        Ok(s) if s.trim().is_empty() => Ok(BTreeMap::new()),
        Ok(s) => Ok(serde_json::from_str(&s)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(e.into()),
    }
}

/// Saves a provider's API key into the user key store with restrictive permissions.
pub fn set(provider: &str, secret: &str) -> Result<()> {
    let key_name = normalize_provider(provider)?;
    let secret = secret.trim();
    if secret.is_empty() {
        return Err(HallError::usage("API key cannot be empty"));
    }
    let mut all = load_all()?;
    all.insert(key_name, secret.to_string());
    write_all(&all)
}

/// Removes a stored API key. Returns `true` if a key was removed.
pub fn unset(provider: &str) -> Result<bool> {
    let key_name = normalize_provider(provider)?;
    let mut all = load_all()?;
    let removed = all.remove(&key_name).is_some();
    if removed {
        write_all(&all)?;
    }
    Ok(removed)
}

/// Resolves the API key for `provider_name`: env var first, then stored key.
/// Returns `(secret, source)` where `source` is `"env:<VAR>"` or `"store"`.
pub fn resolve(provider_name: &str, provider: &ApiProvider) -> Option<(String, String)> {
    if let Some(env_var) = &provider.api_key_env
        && let Ok(v) = std::env::var(env_var)
        && !v.trim().is_empty()
    {
        return Some((v.trim().to_string(), format!("env:{env_var}")));
    }
    let lower = provider_name.trim().to_ascii_lowercase();
    let all = load_all().ok()?;
    all.get(&lower)
        .filter(|v| !v.trim().is_empty())
        .map(|v| (v.trim().to_string(), "store".into()))
}

/// Masks a secret for display: keeps at most the first 4 and last 4 chars.
pub fn mask(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() <= 8 {
        return "****".into();
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}…{tail}")
}

fn normalize_provider(name: &str) -> Result<String> {
    let clean = name.trim().to_ascii_lowercase();
    if clean.is_empty()
        || !clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(HallError::new(
            ErrorCode::Usage,
            format!("invalid provider name `{name}`: use letters, digits, - or _"),
        ));
    }
    Ok(clean)
}

fn write_all(all: &BTreeMap<String, String>) -> Result<()> {
    let p = store_path();
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent)?;
    }
    let body = serde_json::to_string_pretty(all)?;
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let tmp = p.with_extension("json.tmp");
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(body.as_bytes())?;
        f.sync_all()?;
        fs::rename(tmp, &p)?;
    }
    #[cfg(not(unix))]
    {
        fs::write(&p, body)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_secrets_safely() {
        assert_eq!(mask("short"), "****");
        assert_eq!(mask("sk-1234567890abcdef"), "sk-1…cdef");
    }

    #[test]
    fn rejects_invalid_provider_names() {
        assert!(normalize_provider("").is_err());
        assert!(normalize_provider("foo/bar").is_err());
        assert_eq!(normalize_provider("OpenRouter").unwrap(), "openrouter");
    }
}

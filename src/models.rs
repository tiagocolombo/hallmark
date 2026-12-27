//! Model suggestions for the settings that name one; any other ID works too.

use std::path::PathBuf;

use serde_json::Value;

const ALIASES: usize = 4;

/// The aliases, then the full IDs to suggest when Claude Code's catalog can't
/// be read. See <https://code.claude.com/docs/en/model-config>.
pub const CLAUDE_CODE: &[&str] = &[
    "fable",
    "opus",
    "sonnet",
    "haiku",
    "claude-fable-5-2",
    "claude-fable-5-1",
    "claude-opus-5-6",
    "claude-opus-5-5",
    "claude-sonnet-5-6",
    "claude-sonnet-5-5",
    "claude-haiku-5-5",
];

/// The aliases and the full IDs Claude Code offers now.
pub fn claude_code() -> Vec<String> {
    let (aliases, built_in) = CLAUDE_CODE.split_at(ALIASES);
    let ids = catalog()
        .map(|(_, ids)| ids)
        .unwrap_or_else(|| built_in.iter().map(|m| m.to_string()).collect());
    aliases.iter().map(|m| m.to_string()).chain(ids).collect()
}

/// Where the model list comes from, for `hall doctor`. It leaves out the
/// catalog's file name, which holds an account ID.
pub fn source() -> String {
    let dir = catalog_dir().unwrap_or_default();
    let dir = dir.display();
    match catalog() {
        Some((true, _)) => format!("this account's Claude Code catalog in {dir}"),
        Some((false, _)) => format!("Claude Code's published catalog in {dir}"),
        None => format!("built-in list: no usable catalog in {dir}"),
    }
}

fn catalog_dir() -> Option<PathBuf> {
    Some(
        crate::paths::claude_config_dir()?
            .join("cache")
            .join("model-catalog"),
    )
}

/// The IDs in the model catalog Claude Code caches and refreshes, and whether
/// it's the account's own. The cache is undocumented, so anything unexpected
/// in it means no catalog.
fn catalog() -> Option<(bool, Vec<String>)> {
    if cfg!(test) {
        return None; // unit tests don't depend on this machine's Claude Code
    }
    std::fs::read_dir(catalog_dir()?)
        .ok()?
        .flatten()
        .filter_map(|f| {
            let modified = f.metadata().ok()?.modified().ok()?;
            let v: Value = serde_json::from_slice(&std::fs::read(f.path()).ok()?).ok()?;
            // An account's own catalog beats the one published for everyone.
            let account = v.pointer("/catalog/config/models");
            let models = account
                .or_else(|| v.pointer("/document/surfaces/cc/model_selector_config/0/models"))?;
            let ids = ids(models);
            (!ids.is_empty()).then_some((account.is_some(), modified, ids))
        })
        .max()
        .map(|(account, _, ids)| (account, ids))
}

fn ids(models: &Value) -> Vec<String> {
    models
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["disabled"] != true)
        .filter_map(|m| m["id"].as_str())
        .map(String::from)
        .collect()
}

/// What to suggest for `key`: `models` when it names one, else nothing.
pub fn suggested(key: &str, models: &[String]) -> Vec<String> {
    let last = key.rsplit('.').next().unwrap_or(key);
    let model = key.starts_with("budget.")
        && (last == "model" || last == "fallback" || last.ends_with("_model"));
    match key {
        "verify" => std::iter::once("off".to_string())
            .chain(models.iter().cloned())
            .collect(),
        _ if model => models.to_vec(),
        _ => Vec::new(),
    }
}

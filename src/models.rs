//! Model suggestions for the settings that name one; any other ID works too.

/// Kept by hand: Claude Code has no command that lists its models.
/// See <https://code.claude.com/docs/en/model-config>.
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

pub fn suggested(key: &str) -> Vec<String> {
    let last = key.rsplit('.').next().unwrap_or(key);
    let model = key.starts_with("budget.")
        && (last == "model" || last == "fallback" || last.ends_with("_model"));
    let off = (key == "verify").then_some("off");
    if !model && off.is_none() {
        return Vec::new();
    }
    off.into_iter()
        .chain(CLAUDE_CODE.iter().copied())
        .map(String::from)
        .collect()
}

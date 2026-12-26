//! The models each coding agent offers, for the settings that name one.
//! Suggestions only: a model setting takes any ID the agent accepts, so a
//! model newer than this list, or another provider's ID, still works.
//! Hallmark runs every model through Claude Code (ADR 0006); another agent
//! would bring its own list here.

/// Claude Code's `--model`: the aliases, which follow the newest version,
/// then full IDs, which pin one. The CLI has no command that lists them; see
/// <https://code.claude.com/docs/en/model-config>.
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

/// The values to suggest for a settings key, or none when it names no model.
pub fn suggested(key: &str) -> Vec<String> {
    let last = key.rsplit('.').next().unwrap_or(key);
    let model = key.starts_with("budget.")
        && (last == "model" || last == "fallback" || last.ends_with("_model"));
    // The verifier is a model, or "off".
    let off = (key == "verify").then_some("off");
    if !model && off.is_none() {
        return Vec::new();
    }
    off.into_iter()
        .chain(CLAUDE_CODE.iter().copied())
        .map(String::from)
        .collect()
}

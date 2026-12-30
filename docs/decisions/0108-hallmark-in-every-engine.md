# 0108. Hallmark in every engine

Status: Accepted, 2026-12-29. Amends 0009, 0079, 0104.

## Context

Only Claude Code got all of Hallmark. Antigravity got hooks in a shape it
doesn't read, Codex and OpenCode a `.mcp.json` they don't read, and Gemini
CLI nothing.

## Decision

- **One hook, five protocols.** `hall hook <event> --engine <name>` reads
  each tool's input and answers in its format; without `--engine` the input's
  shape tells. `src/harness.rs` translates, and the gate stays one. Codex and
  OpenCode hooks can't ask, so there `capture.mode = "ask"` denies.
- **User-level files**, since hooks and MCP name this machine's `hall`:

  | Engine | Where |
  | --- | --- |
  | Antigravity | a plugin in `~/.gemini/config/plugins/hallmark` |
  | Gemini CLI | an extension in `~/.gemini/extensions/hallmark` |
  | Codex | `config.toml`, `hooks.json`, `AGENTS.md` and `skills/` in `$CODEX_HOME` or `~/.codex` |
  | OpenCode | `opencode.json`, `plugins/hallmark.js`, `hallmark/AGENTS.md` and `skills/` in `~/.config/opencode` |

- **One list of files.** `src/integrations.rs` works out each file from what
  is there. Setup writes those that differ; `hall doctor` and
  `hall engines check` only compare. So a repeat changes nothing, and a check
  starts no model.
- **Merging keeps yours.** Only Hallmark's entries change. A file that can't
  be parsed, such as an `opencode.json` with comments, stops that setup before
  anything is written. Writes are atomic and hold a lock.
- **Skills you wrote stay yours.** Codex and OpenCode share one `skills/`
  directory with you, so a same-named skill without Hallmark's mark stops the
  setup.
- **Answers reach the engine that asked.** Claude Code and Antigravity resume
  the session. Antigravity's hooks don't say what `hall ask` printed, so the
  question is linked by its words. Gemini CLI and OpenCode start a new run with
  the item's request and the answer. No run starts for Codex, whose sandbox
  can't commit or submit its work (ADR 0099), or for their questions about no
  item, which would have no context: the inbox asks you to pass the answer on.
- **The web app** may run `hall setup <engine>`, and no other setup.

## Consequences

- Codex asks you to trust new hooks once (`/hooks`).
- Antigravity's `PostToolUse` doesn't carry the command's output, so a session
  that runs `hall new` is bound at its first edit in the item's worktree.
- Token usage is read only from Claude Code's transcripts.
- `hall setup antigravity` takes its old entries out of `.agents/hooks.json`.

# 0079. Harnesses: development sessions with any agent

Status: Accepted, 2026-11-28. Amends 0005, 0009, 0010. Amended by 0105. Part of the 0.4 plan
([docs/plans/v0.4.md](../plans/v0.4.md), section 4).

## Context

A development session is seen only through Claude Code's hooks (ADR 0005,
0009): prompt capture, the edit gate, the push gate, session binding and
resuming on an answer. A person in another harness, an editor, or a plain
terminal bypasses all of them. ADR 0010 already says the gates keep honest
agents on the path and aren't a sandbox, and that branch protection, and
later the merger (ADR 0048), is the final control.

## Decision

The guarantees move to layers every agent passes through. Native hooks add
capture.

1. **Git hooks.** Hall-managed `pre-commit`, `post-commit` and `pre-push`
   hooks only call `hall hook git-<event>`. They are one-line `sh` stubs,
   which Git for Windows runs too. How they're installed depends on what the
   repo already has:
   - **A hook manager** (husky, lefthook, pre-commit) already owns the
     hooks: hall adds its stubs through that manager's config, and never
     takes over `core.hooksPath`.
   - **Plain `.git/hooks` scripts:** hall points `core.hooksPath` at its own
     directory and chains each existing script after its stub.
   - **Reporting:** `hall doctor` says which way was used.
     `hall init --no-git-hooks` leaves git alone.
2. **`hall mcp`**, an MCP server over stdio that offers the agent commands
   as tools: `new`, `plan`, `status`, `findings`, `propose-ready`, `ask`,
   `attach`, `threads`, `memory search`.
3. **Instructions in every dialect**, from one source, written into
   `CLAUDE.md` and `AGENTS.md`, plus Antigravity's own rules location, which
   M0 pins, whichever the project uses.
4. **Native hooks where present.** Claude Code keeps today's plugin.
   Antigravity CLI gets an adapter in 0.4.0 (hooks in `.agents/hooks.json`
   or the user's `~/.gemini/config/hooks.json`), and Codex one in 0.4.x, for
   whatever their hooks cover: prompt capture, the edit gate, session
   binding, resuming. Spike S2 showed Antigravity's `PreToolUse` hook fires
   in `agy -p`, receives the full command line, and denies it with
   `{"decision":"deny"}`, which is enough for the push gate and the edit
   gate. Where a harness can't
   resume a session, the answer restarts the work from its work order (ADR
   0086).

**What decides what reaches the base:**
- the hallmark note on the exact commit (ADR 0045);
- the merger, or a local merge (ADR 0083), as the only way in;
- on GitHub, branch protection with a required `hallmark` commit status.

Hooks can be skipped (`git push --no-verify`), so they are never the only
lock.

Commits made outside an item are offered for `hall adopt` from the inbox,
which sends them through the front door (ADR 0076). `hall setup
claude|antigravity`, and `codex` in 0.4.x, installs what each harness takes.

## Consequences

- An item built in Antigravity CLI or in a plain editor is recorded at
  commit and gated at push, like one built in Claude Code. What each harness records of
  prompts and turns depends on its hooks.
- `hall init` on an existing repo changes git configuration for the first
  time. Chaining, hook managers and `--no-git-hooks` keep it from breaking
  a repo's own hooks, and the upgrade notes say so.
- The edit gate before an item exists stays a Claude Code feature where
  other harnesses lack a matching hook. Elsewhere, unrecorded work is caught
  at commit.
- Windows depends on Git for Windows' `sh` for the stubs. CI on Windows is
  the check.

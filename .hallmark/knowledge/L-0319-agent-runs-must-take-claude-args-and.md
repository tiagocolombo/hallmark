---
id: L-0319
kind: rule
scope: ["src/runner.rs", "src/config.rs"]
lens: security_tenancy
source: ["H-0092/F3"]
status: accepted
used: 0
---
# Agent runs must take claude_args and [sandbox] only from the main checkout's config, never from an item worktree's .hallmark.toml.

A linked worktree's .hallmark.toml is editable by the agent, so trusting it for claude_args or [sandbox] would let a run loosen its own sandbox. Runs started from a worktree, such as intake through hall new or library distill, are the case to exercise. A test should load a worktree-only config and fail if the trust check is replaced by true, because tests that set [sandbox] only in the main checkout miss this direction.

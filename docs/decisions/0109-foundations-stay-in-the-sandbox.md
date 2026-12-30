# 0109. A new project's foundation stays in the sandbox

Accepted. Amends [0053](0053-sandbox-every-headless-run.md),
[0080](0080-projects.md) and [0099](0099-codex-writers.md).

## Context

A foundation run starts a generator that downloads and runs code nobody has
reviewed, before the project has any gates. An install script could read
credentials and send them away, or leave something in a package cache that
other projects use. The first design gave the Builder bare `Bash` and the
shared caches, let a person open the whole network to Codex, and asked a
person to run the new gates with their own privileges.

## Decision

- **Only Claude Code in its command sandbox builds a foundation.** It is the
  engine whose sandbox limits commands to named hosts and keeps them from
  `deny_read`. With another engine, or no sandbox (`mode = "off"`, native
  Windows in `auto`), the item is held before the run starts. No setting
  allows it, and the run never falls back to another engine.
- **No bare `Bash`.** The run gets rules for the generator, package manager
  and tests of its stack's registries. `dev_commands` adds others.
- **No shared package cache.** Package managers download into
  `hall-cache` in the worktree's own git directory, which is removed with the
  worktree. `[sandbox] private_caches = true`, which the foundation must
  commit when it names a registry, does the same for later runs that write. A
  sandboxed Codex is the exception: it can write neither that folder nor your
  caches.
- **The new gates run only inside the Builder's sandbox**, from its
  `hall propose-ready`. Anywhere else, Hallmark runs nothing from the branch:
  the other checks apply and the item waits for a person.

## Consequences

- The sandbox is the boundary. A permitted `npm create` still runs downloaded
  code, but with the worktree's files and the stack's registries only.
- A person whose Builder is another engine builds the foundation in a session,
  or sets the Builder to Claude for it.
- Every item downloads its packages again.
- Once the foundation is reviewed and merged, its gates run as any
  repository's do: the daemon runs them for later items with your privileges,
  outside this sandbox (ADR 0053 covers model runs only).

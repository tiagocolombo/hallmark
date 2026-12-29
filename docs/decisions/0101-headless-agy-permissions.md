# 0101. Headless agy writers run in auto mode, inside a checked sandbox

Accepted. Amends ADR 0099. Amended by [0103](0103-agy-runs-the-gates.md).

Headless `agy` denies any command that would need approval. With
`--mode accept-edits` and allow rules only, writers and reviewers failed with
"permission denied: command".

## Decision

A sandboxed Builder or fixer runs `agy` with `--sandbox --mode auto`. It may
run commands beyond its allow rules, held in by the sandbox and by deny rules:
no writing to the read-only grants, no reading `[sandbox] deny_read` (denied
to every `agy` run), and none of the commands Hall runs itself (`git add`,
`git commit`, `hall fixed`, `hall propose-ready`). With `[sandbox] mode =
"off"` it keeps `--mode accept-edits`, where only the allow rules run.

`agy`'s sandbox silently does nothing where the OS can't run it
(docs/spikes.md S2). As ADR 0078 requires, Hall checks first and refuses a
write run there unless `[sandbox] mode = "off"`: `sandbox-exec` must work on
macOS, an unprivileged user namespace on Linux, and Windows must be build
22000 or later. This tries what the sandbox is built on, not `agy` itself.

Role `allowed_tools` are forwarded as `--settings` `command(...)` allow rules:
`Bash(...)` entries as they are, `Grep` as `grep`, and `Glob` as `ls` and
`git ls-files`. `find`, `rg` and `git grep` are left out because `-exec`,
`--pre` and `-O` run other programs, and a reader may have no sandbox to hold
them.

Auto mode isn't available to every account (docs/spikes.md S2). `agy` then
uses its default mode, so a sandboxed writer also gets allow rules for edits
in its worktree.

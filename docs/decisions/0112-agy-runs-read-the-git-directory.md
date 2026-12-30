# 0112. Headless agy runs can read the worktree's Git directory

Accepted. Amends ADR 0103. Amended by [0113](0113-self-healing-workers-and-engine-failover.md).

An item's worktree is a linked one: its `.git` is a file that names a directory
inside the main checkout's `.git`. `agy`'s sandbox let commands read the
worktree only, so every `git` command failed with "not a git repository". The
model then opened the `.git` file to see why. `agy` asks before a tool reads a
`.git` path, nobody can answer in a headless run, and it cancelled the run
(H-0174's Builder, twice, with a fallback engine configured but not tried).

## Decision

**A sandboxed run may read its Git directory.** Every `agy` run inside the
sandbox gets `read_file` rules for its worktree's `.git` and, in a linked
worktree, for the main checkout's `.git`. There is no write rule: Hall commits
what a sandboxed writer changed (ADR 0099). `deny_read` still wins.

**The `.git` file alone opens nothing.** An agent can edit it, so it could name
any directory for the next run to read. Hall adds the rules only when the
directory it names is a `worktrees/<name>` entry whose own `gitdir` file names
this worktree back, as Git writes it. A `.git` that is a symlink, or a
submodule's, gets no rule.

**A denied permission is the engine's failure.** "agy permission denied in
headless mode" now moves a run on to the next configured engine, as a launch
failure does. Since ADR 0113 that no longer needs an unchanged worktree.

## Checked

With `agy` 1.6.5 on macOS, in H-0174's worktree and `--sandbox --mode auto`:
without the rules, `git status` failed and reading `.git` cancelled the run;
with them, both worked, as did `git log` and `git diff`. This also shows that
`--settings` carries `read_file` rules into the sandbox, which ADR 0103 had
left to be probed. Linux and Windows are not checked.

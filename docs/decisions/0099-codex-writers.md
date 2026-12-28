# 0099. Hall commits sandboxed writers’ changes

Accepted. Amends ADR 0053, ADR 0071 and ADR 0078.

A linked worktree keeps its Git index, branch refs and Hall journal outside
the checkout. Sharing those directories with a writer would let one item
change other items or branches.

Hall runs the Codex Builder and fixer in `workspace-write` mode and the
Antigravity (`agy`) Builder and fixer with `--sandbox --mode auto`,
with no additional writable roots. The existing explicit sandbox-off setting
still applies, and Antigravity then uses `--mode accept-edits`. The writer
returns its summary, completion flag and exact file list. Hall checks its
current lease, item, worktree, Git directory, branch, HEAD and clean index.
It requires the reported paths to match the changed files and stages those
literal paths only. Hall commits and uses its normal proposal or fix flow.
Incomplete reports and mismatches leave the work for inspection or retry.

Mediated Git operations use an empty hooks directory. Hall runs its own
capture gate and commit recorder directly. A failed commit restores the
previously clean index and preserves edits for another attempt.

For read-only directory grants (`allow_read_dir`, such as the fixer's
`checks/` log directory and the librarian's `library/learnings/` directory),
Antigravity receives `--add-dir` paired with `--settings` `read_file` allow
rules and `write_file`/`edit_file` deny rules so those paths remain read-only.

Headless `agy` denies any command that would need approval. Role
`allowed_tools` are therefore forwarded as `--settings` `command(...)` allow
rules: `Bash(...)` entries as they are, `Grep` as `grep` and `git grep`, and
`Glob` as `ls` and `git ls-files`. `find` and `rg` are left out because
`-exec` and `--pre` run other programs. In auto mode a writer may run other commands too, inside
the sandbox. Deny rules name what it may not do: write to the read-only
grants, read `[sandbox] deny_read` (denied to every `agy` run), or use the
commands Hall runs itself (`git add`, `git commit`, `hall fixed`,
`hall propose-ready`). Auto mode isn't available to every account
(docs/spikes.md S2); `agy` then uses its default mode, so a sandboxed writer
also gets allow rules for edits in its worktree.

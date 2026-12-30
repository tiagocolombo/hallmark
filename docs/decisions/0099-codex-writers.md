# 0099. Hall commits sandboxed writers’ changes

Accepted. Amends ADR 0053, ADR 0071 and ADR 0078. Amended by
[0101](0101-headless-agy-permissions.md),
[0107](0107-a-partial-fix-is-submitted.md) and
[0109](0109-foundations-stay-in-the-sandbox.md).

A linked worktree keeps its Git index, branch refs and Hall journal outside
the checkout. Sharing those directories with a writer would let one item
change other items or branches.

Hall runs the Codex Builder and fixer in `workspace-write` mode and the
Antigravity (`agy`) Builder and fixer with `--sandbox --mode accept-edits`,
with no additional writable roots. The existing explicit sandbox-off setting
still applies. The writer returns its summary, completion flag and exact file
list. Hall checks its current lease, item, worktree, Git directory, branch,
HEAD and clean index. It requires the reported paths to match the changed
files and stages those literal paths only. Hall commits and uses its normal
proposal or fix flow. Incomplete reports and mismatches leave the work for
inspection or retry.

Mediated Git operations use an empty hooks directory. Hall runs its own
capture gate and commit recorder directly. A failed commit restores the
previously clean index and preserves edits for another attempt.

For read-only directory grants (`allow_read_dir`, such as the fixer's
`checks/` log directory and the librarian's `library/learnings/` directory),
Antigravity receives `--add-dir` paired with `--settings` `read_file` allow
rules and `write_file`/`edit_file` deny rules so those paths remain read-only.
Role `allowed_tools` `Bash(...)` entries are forwarded as `--settings`
`command(...)` allow rules inside `--sandbox`.

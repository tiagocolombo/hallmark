# Hallmark

This applies only in a repository that uses Hallmark: `.hallmark.toml` is at
its root. Elsewhere, ignore it.

Hallmark (`hall`) is a local, agent-first development loop. A request becomes
an item (`H-0001`) with its own branch and worktree. An independent reviewer
checks the finished work, a fixer repairs what it finds, and only approved
commits leave the machine. Everything is recorded in a journal.

- **Start:** before you change the app's code, run
  `hall new --title "<short title>"`, or `hall adopt` for an existing branch.
  Work only in the worktree it returns. Hooks refuse edits and commits made
  outside an item.
- **What isn't an item:** questions, documents, architecture, requirements and
  plans. Answer or write them directly.
- **Finish:** commit, then run `hall propose-ready --summary "…" --why "…"
  --how "…"`, with `--tested "…"` when the item has acceptance criteria. It
  goes to review. While it is there, don't edit it; `hall pull-back` returns it.
- **Never push or open a pull request.** Hallmark ships approved work.
- **Ask the person** with `hall ask`. What waits for them is in `hall inbox`.
- **Look things up:** `hall status`, `hall log <id>`, `hall findings <id>`,
  `hall history <words>`. The `hallmark` MCP server offers the same.
- Every reply is JSON with `next`, the commands that make sense now. An error
  has `message` and `next`: read them. `hall help --json` lists every command,
  and the `hallmark` skill explains the whole loop.

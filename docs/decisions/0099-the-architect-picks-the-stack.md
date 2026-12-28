# 0099. The Architect picks a new project's stack, as a step of the Builder's

Status: Accepted, 2026-12-28. Builds part of 0080. Amends 0084 and 0096.

## Context

ADR 0080 gives a new project's stack to the Architect: a read-only role whose
design note Hallmark commits. Until now the Builder picked the stack itself
when the brief named none (ADR 0096), and wrote down no reasons that the
review, or a later item, could read.

## Decision

- **Which item.** Only the foundation of a brief's plan. The decision that
  made the item (`created.backlog.plan`) carries the `foundation` mark, which
  only `hall project new --brief` gives. No other item, and no repository that
  was added, starts the Architect.
- **When.** In the Builder's worker, on a tick of its own before the Builder's
  first run. A foundation whose branch already has a commit, or files an
  earlier run left, has its stack and gets no Architect. The Builder starts on
  the next tick. Like the Builder, it leaves
  an item a session works on alone, and stops when a session takes it over.
- **What it does.** `agents/architect.md` gets the foundation's request, which
  holds the whole brief, and returns a `stack` and a `note`
  (`schemas/architect.json`). A stack the brief names is the one to pick;
  otherwise the simplest that suits it. It still asks no question (ADR 0096).
- **It writes nothing.** Its tools are Read, Grep and Glob. Hallmark writes
  `docs/stack.md`, with the stack in its heading, and commits it on the item's
  branch. The Builder's prompt points to it.
- **The commit is the mark.** Once the branch's history has the note, the
  Architect never runs again for the item, however often the Builder is
  retried. There is no new event or state.
- **The Front Desk's budget.** It runs under `[budget.intake]`, as the Product
  Manager and the Lead do: its model, its $0.50 cap per run and its time
  limit. A run once per project doesn't earn settings of its own. A run that
  fails, or a note that can't be committed, is tried once more, then the item
  is held.

## Consequences

- The stack and its reasons are reviewed with the foundation, and stay in the
  project for later items to read.
- A foundation a person builds in their own session gets no note: they pick
  the stack.
- To overrule the pick, pull the item back with a reason. The Builder gets
  your words.

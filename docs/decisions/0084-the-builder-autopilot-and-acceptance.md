# 0084. The Builder, autopilot, previews and acceptance

Status: Accepted, 2026-11-28. Amends 0014, 0068. Amended by 0100: a new
project's foundation gets an Architect's run first. Amended by 0102: Autopilot
is the default for added repositories too. Amended by 0113: missing worktrees
are recreated when the branch exists, and the next engine goes on from a failed
one's edits. Part of the 0.4 plan
([docs/plans/v0.4.md](../plans/v0.4.md), section 7).

## Context

In 0.3, a person or their Claude Code session builds every item. The daemon
reviews, fixes, ships and merges, but nothing builds. A non-developer can't
build, and a developer who wants the backlog worked overnight has to sit in
a session. People who judge work by using it, not by reading a diff, have no
way to try a story before or after it merges.

## Decision

### The Builder

- **What it builds:** a started item that no session claims, in a headless
  development run on the `builder` role's engine (ADR 0078), in its
  worktree, from its work order (ADR 0086).
- **How it runs:**
  - it commits as it goes;
  - it asks with `hall ask`, by default as an assumption that it states and
    goes on with, and blocking only when there's no safe default (ADR
    0086);
  - it ends with `hall propose-ready`.

  It has the same sandbox and budgets as the Fixer.
- **Building it yourself.** *Open in…* opens the worktree in Claude Code,
  Antigravity CLI or an editor. A session that binds to the item takes it
  over, and the Builder stops at its next step.

### Autopilot levels, per project

| Level | Starts items | Says "ready" | Merges |
| --- | --- | --- | --- |
| Manual | the person | the person | the person |
| Assisted (default for added repositories) | the person | the agent, when nothing is left to confirm | the person, or the merger |
| Autopilot (default for new projects) | the backlog, within `[plan] wip` | the agent | the merger, or locally (ADR 0083) |

### Previews and acceptance

- **The preview definition.** `[preview]` declares how the project runs
  itself (processes and a URL, the way rig's `[processes]` do). The
  foundation item writes it (ADR 0080).
- **Running a preview.** *Preview* (`hall preview <id> | --base`) runs a
  story's worktree, or the merged base. Each preview gets its own port
  through `PORT`, and `HALL_PREVIEW_PORT_<NAME>` for further processes, so
  several previews run side by side.
- **Accepting.** `hall accept <id> [--note]` records `accepted` on the
  story. *Ask for changes* is `hall talk` on the story, and the desk turns
  it into a request (ADR 0076).
- **When acceptance blocks.** `[preview] accept = "before_merge"` holds a
  hallmarked story (state `held`, reason: acceptance) until it's accepted.
  The default, `after_merge`, never blocks the loop.

### 0.4.x, designed now

- **Screenshots as evidence.** For a story with visible changes, the
  Builder attaches screenshots of each screen a criterion names, using the
  harness's own browser tools where present. Hall ships no browser.
- **Goals.** `hall goal set "<goal>" [--until] [--budget]` lets the
  orchestrators decide questions they'd otherwise bring to the person,
  within the goal. Each decision is marked as made in the person's absence
  and listed in a digest to confirm or reverse. Dropping issues, publishing
  and spending past the budget still wait.
- **Automations.** `hall automation add "<request>" --every <cron>` sends a
  request through the front door each time it fires.

## Consequences

- With Autopilot, a backlog becomes merged work with no session open. The
  gates, the test-first review (ADR 0036), the criteria and previews carry
  the weight that a person reading the diff used to.
- The Builder spends model usage continuously. WIP limits and budgets (ADR
  0016) bound it, and budgets stay on by default.
- A Builder and a person's session can't work the same item: binding takes
  the lease (ADR 0014).
- Previews run project code on the person's machine, from the web app. They
  run only from a hallmarked or started worktree of a registered project.

# 0085. Tracker events: rank, labels, assignees, relations, priorities

Status: Accepted, 2026-11-28. Amends 0068. Part of the 0.4 plan
([docs/plans/v0.4.md](../plans/v0.4.md), section 6).

## Context

ADR 0068 gives items stories, criteria and priorities (`now`, `next`,
`later`), and designs plans, a backlog and dependencies. A tracker people use
every day needs more: a manual order inside a priority, free labels, who
builds an item, relations beyond "after", and priorities that say "drop
everything" and "no opinion". The concepts follow Linear's, so they feel
familiar.

## Decision

New journal events, folded by `state::next` like the rest, with commands
that never prompt:

| Event | Fields | Command |
| --- | --- | --- |
| `ranked` | `rank` (a fractional index inside the priority) | `hall rank <id> --before <id> \| --after <id> \| --top \| --bottom` |
| `labeled` | `add`, `remove` | `hall label <id> +<label> -<label>` |
| `assigned` | `assignee`: an engine (`builder@antigravity`), a harness session, or `person` | `hall assign <id> <assignee>` |
| `related` | `kind` (`blocks`, `related`, `duplicate_of`, `follow_up_of`, `feature`), `other`, `removed` | `hall relate <id> <kind> <other>` |

- **Priorities:** `urgent`, `high`, `medium`, `low` and `none`. These store
  as today's `now`, `next` and `later`, plus `urgent` and `none`, and old
  values read as before.
- **Estimates** stay weighted tokens (ADR 0016), shown as sizes XS to XL.
- **`hall board [--group-by] [--order-by] [--filter]`** returns a whole view
  in one reply: issues grouped, ordered and filtered, with what each waits
  for. The web app and the orchestrators' digest (ADR 0086) both use it.
- **A person's call wins** (ADR 0068). A rank, priority or label the person
  set isn't changed by a desk `reprioritize` without proposing it first.
- Comments are the desk's `message` events (ADR 0076). Cycles are left out:
  the WIP limit and autopilot do that work.

## Consequences

- The web app can be a real tracker, with one command per view and one
  event per change.
- Fractional ranks never rewrite other items' events, so the journal stays
  append-only (ADR 0003, 0008).
- `blocks` replaces ADR 0068's `after` in the words people see. `after`
  stays as an alias in the CLI.

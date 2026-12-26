# 0076. One front door and the desk

Status: Accepted, 2026-11-28. Amends 0024, 0029, 0044, 0068, 0070. Amended
by 0092. Part of
the 0.4 plan ([docs/plans/v0.4.md](../plans/v0.4.md), sections 1 and 1a).

## Context

`hall new` plans a request with the PM and the Lead (ADR 0068), but
`--no-split`, `--title`, `--issue` and `--branch` skip or weaken planning,
`hall adopt` skips it entirely, and feedback after shipping starts work
without a story. Work that skipped the front door has no criteria, so the
reviewer can't check it against a Definition of Done, and the PM and the
Lead don't know it exists until it's on the board.

Once work is planned, a person who wants to change it has no proper channel.
They edit a story by hand, tell the agent at work directly, or drop the
issue and start again. Whatever they do, the planners never learn what was
asked and why, and a change to work under review throws that review away
without anyone weighing the cost.

## Decision

### Every request goes through the PM and the Lead

Every channel becomes a request to the same planner. That means the web
composer, `hall new`, `hall plan`, a list (ADR 0081), a GitHub issue,
"ask for changes" after a preview, a comment on a closed story, new scope
on an open PR, a revert on the base (ADR 0061), `hall adopt`, and an
agent's `hall new` from a session.

- `hall new "<request>"` is `hall plan` with one request.
- `hall adopt` has the PM write the story and criteria from the diff after
  the fact, so adopted work has a Definition of Done too.
- **Fixes inside the loop aren't requests.** Failing checks, findings,
  rebases, red CI and conflicts stay with the Fixer and Delivery.
- **`--direct` is the one way around the plan** and replaces `--no-split`
  (kept as an alias in 0.4). It skips the Lead's plan, not the Definition of
  Done: it takes `--criteria`, or the PM writes criteria in one fast-tier
  run. It's recorded on the item, shown on its card, and off in the web app
  unless a setting allows it.

### Request types

The PM classifies every request as `feature`, `bug`, `question`,
`research`, `design`, `docs`, `chore` or `ops`. The type decides the path
(plan, section 1). The person never picks it, but can correct it at the
desk.

- A `bug` gets its failing case as a criterion, and the regression test
  comes first (ADR 0036).
- A `question` is answered at the desk and creates no issue.
- `research` is a spike that ends in a design note (ADR 0068, 0075).
- A `design` request goes to the Designer (ADR 0075).
- For `ops`, the Lead chooses between fixing forward, reverting and asking
  the person.

### The desk

Every issue and plan that isn't final, and the project itself, has a
conversation with the PM and the Lead. What the person says there is handled
by them, never passed straight to the agent at work.

- **Where:**
  - on an issue in any state before it's final;
  - on a plan before it's applied;
  - on the project ("Ask the factory");
  - as a reply on any agent thread (ADR 0070).

  On a final issue, the same box sends a new request linked to it.
- **Who reads it:** the PM first, for what and why. The PM hands over to the
  Lead for how and when. `--to` picks who reads it first.
- **What it returns:** one structured decision, validated against a schema:
  `answer`, `ask_back`, `amend`, `reprioritize`, `note` (ADR 0044),
  `pull_back`, `follow_up`, `new`, `split`, `hold`, `release` or
  `propose_drop`.
- **How the state shapes the decision:**
  - before work starts, amend freely;
  - in development, amend, and the Builder is told at its next step;
  - on a frozen commit, a new requirement defaults to a `follow_up`, so the
    review isn't lost, and a correction is a `pull_back` or a `note`;
  - shipped with its PR open, a `follow_up`, or a `pull_back` through
    `hall adopt`.

  The reply states the trade-off.
- **Big moves wait for the person:**
  - `answer`, `ask_back`, `note`, and `amend` before work starts, apply at
    once;
  - a `pull_back` of a frozen commit, a `split`, a `propose_drop`, and
    anything that touches another issue, come back as proposed and are
    applied with `hall talk apply`.
- **The person's direct controls stay:** priority, rank, labels, start, and
  drop with a reason, as ADR 0068 has it. What the issue *is* (its story,
  criteria and scope) changes only through the desk.

### Commands and records

- `hall talk <id | P-n | project> "<message>" [--to pm|lead] [--thread <id>]
  [--wait [<secs>]]` journals the message and returns at once with
  `reply: "pending"`. `--wait` blocks until the decision arrives. The web
  app streams the reply over server-sent events.
- `hall talk apply <decision>` applies a proposed decision.
  `hall talk <id> --list` shows the conversation.
- The events are `message { from, thread, text }` and
  `desk_decision { decision, applied, reason, read_at }`. The desk is a
  thread kind (`desk`) in `hall threads`.
- Desk runs are booked to room `front` as roles `pm` and `lead`, on the
  intake budget, with a short timeout. The role `intake` becomes `lead`, and
  `intake` stays as an alias.

## Consequences

- Every piece of work has a story and criteria, so review always has a
  Definition of Done.
- Planning every request costs tokens. ADR 0077's memory and the fast path
  keep it cheap. The target is that planning and desk runs together cost
  under 10% of an issue's build and review, and `hall stats` reports it.
- A person never has to know which agent is at work, or in what state, to
  change their mind. The desk weighs the cost of changing course and says
  it.
- `--no-split` becomes an alias. Scripts that used
  `--title` without planning now get a story written for them.
- Changes to how decisions apply on a frozen commit need care in
  `state::next`. The `pull_back` transition is new (plan, *Contract
  changes*).

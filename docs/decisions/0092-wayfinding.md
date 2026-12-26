# 0092. Wayfinding: the PM and the Lead chart what isn't clear yet

Status: Proposed, 2026-12-26. Amends 0068, 0076, 0086. Part of the 0.4 plan
([docs/plans/v0.4.md](../plans/v0.4.md), section 1c).

## Context

The PM and the Lead turn a request into stories in one pass, with a few
grooming questions (ADR 0068, 0076). That works when the request is clear. It
fails on "an app for my recipes" or "move us to multi-tenant": the first
answers decide which questions come next, so one pass either guesses or asks
about things that may never matter. The stories that come out look precise
and aren't.

Matt Pocock's `wayfinder` skill
([github.com/mattpocock/skills](https://github.com/mattpocock/skills), MIT)
is a method for exactly this. It names a **destination**, keeps a **map** of
**decision tickets** with blocking edges, works the **frontier** (the
decisions that can be taken now), and writes down the **fog** (what can't be
asked precisely yet) instead of slicing it. It uses his `grilling` (ask the
whole frontier in one round, each question with a recommended answer; look
facts up, never ask for them) and `domain-modeling` (settle the words).

The skill can't be mapped to the planner as it is (ADR 0038):

- it's interactive, and a run of the PM or the Lead is headless;
- it creates issues, assigns them, pushes research branches and starts
  sub-agents, while read roles never write (ADR 0078);
- its map would live in GitHub issues or `.scratch/`, outside the journal;
- about half of its 12 KB is about operating a tracker, which hall does.

## Decision

**The PM and the Lead use the wayfinder method for a request that isn't
clear enough to plan. Hall keeps the map; the roles only make the judgments.**

### When

- The PM's answer gains `clarity`: `clear` or `foggy`. It's `foggy` when
  the open decisions depend on each other, so no single round of questions
  would settle the stories. Size alone isn't fog: a large, clear request is
  sliced (ADR 0068).
- `clear` is planned as today, at today's cost. Wayfinder has the same rule:
  no fog, no map.
- A person can ask for a map (`hall plan --map "<idea>"`, or *Think it
  through first* in the web app) or refuse one (`--no-map`). `[plan] map`
  is `auto` (default) or `off`.

### The map

A map is a plan (`P-3`) that isn't ready to apply. It's folded from the plan's
journal and has wayfinder's parts:

| Part | Holds | Kept by |
| --- | --- | --- |
| Destination | one or two lines: what's settled when the map is done | the PM, confirmed by the person first |
| Decisions | each a question with a type, what it waits for, and its answer | the PM (product), the Lead (technical) |
| Fog | what's coming but can't be asked precisely yet | both |
| Out of scope | what was ruled out, and why | the PM |

A decision (`P-3.2`) is **not an issue**: it has no branch, worktree, review
or place in the WIP limit. On screen it's named by its title, not its number.
The frontier is computed by hall from what each decision waits for.

### Who settles each type

| Wayfinder's type | In Hallmark |
| --- | --- |
| `grilling` | a question to the person, from the PM (what and why) or the Lead (how), at the desk and in the inbox |
| `research` | a read-only Architect run, which ends in facts with sources; a decision that uses them waits for it |
| `prototype` | the Designer's prototype or diagram, which the person approves (ADR 0075) |
| `task` | a checklist for the person in the inbox ("create the Stripe test account") |

Headless runs have no web tools (ADR 0053), so `research` covers the
repository, the memory and files the person attaches. When a fact is only on
the web, the run says so and it becomes a `task`. Opening the web to a
research run needs its own decision.

### The rules taken from the skills

1. **The destination comes first,** and the person confirms it. It fixes the
   scope.
2. **Ask the frontier in one round.** Every question has a recommended answer
   and is worded so that "yes" accepts it. A question that depends on another
   open one waits for a later round.
3. **Look facts up.** A question the repository or the memory can answer is
   never put to the person.
4. **An agent never answers for the person.** A question on a map has no
   default and never becomes an assumption (ADR 0086). It waits. The one
   exception is a goal the person set (ADR 0084), and those answers are
   listed for them to confirm.
5. **Don't slice the fog.** After each round the roles add the decisions that
   have become sharp, and drop those an answer made pointless.
6. **Plan, don't do.** A map produces decisions, no code.
7. **Settle the words.** A term the answers define goes to the glossary in
   the memory (ADR 0077), and each decision goes to its decisions layer.

One rule changes. Wayfinder resolves one ticket per session, to protect the
context window. Hall records a person's answers itself, and each run starts
clean from the map, so **one run takes in a whole round of answers**. The
floor lease and coalescing (ADR 0086) apply as to any orchestrator run.

### Reaching the destination

The map is done when no decision is open and the fog is empty. Then:

1. The PM writes the stories and criteria from the decisions, and the Lead
   slices and orders them. Each story cites the decisions it comes from.
2. The plan comes back as `proposed`, with a summary of what was understood,
   on every autopilot level. The person's `hall plan apply P-3` confirms it.
3. The issues go to the backlog and are built like any other.

`hall plan apply P-3 --partial` hands off early: it plans the stories whose
decisions are settled and leaves the rest on the map. It's for a person who
wants to see something working before deciding more.

### How the method ships

- As Hallmark's own `wayfinding` prompt pack (ADR 0078), used by the `pm` and
  `lead` roles and rendered for every engine. It's loaded only on a map run,
  so a clear request pays nothing for it.
- It's an adaptation, so it isn't an extension (ADR 0038 keeps an author's
  text unchanged). It credits Matt Pocock, names the upstream commit and
  carries the MIT notice, and the README credits it.
- Everyone gets it, with nothing to enable. The `mattpocock` extension stays
  as it is, and its `to-tickets` still serves the planner's slicing.

### Other skills considered

| Skill | Use |
| --- | --- |
| `grilling` | in the method; rules 2 and 3 also apply to ordinary grooming questions |
| `domain-modeling` | in the method, writing to the memory instead of `GLOSSARY.md` |
| `to-tickets` | already the planner's; also its expand–contract order for wide refactors |
| `research`, `prototype` | the Architect and the Designer do these jobs |
| `to-spec` | not used: stories with criteria are the spec |
| `triage` | not used: a second state machine beside Hallmark's |

### Commands and records

- `hall plan --map|--no-map "<idea>"`; `hall plan P-3` shows the map;
  `hall plan answer P-3 <n> "<answer>"` (ADR 0068) answers one decision;
  `hall plan apply P-3 [--partial]`.
- Plan events: `charted { destination, fog, out_of_scope }`,
  `decision_opened { n, title, question, type, after, recommended }`,
  `decision_settled { n, answer, by, sources }` and
  `decision_closed { n, reason }` for one ruled out or made pointless.
- Runs are booked to the plan, then to the issues it creates, so the receipt
  (ADR 0087) shows what planning cost. `[plan] map_max_usd` caps a map; at
  the cap the PM says what is still open and the person chooses.

## Consequences

- A vague idea becomes stories that rest on recorded decisions, and the
  person sees how far there is to go.
- It takes longer than one pass and needs the person. `--partial` and
  `--no-map` are the ways out, and `clear` requests never enter it.
- Judging fog wrongly is the main risk: too often, and small requests become
  interviews; too rarely, and nothing improves. The PM eval (ADR 0087) gets
  labelled `clear` and `foggy` requests before this is built, and the
  default stays `auto` only if it scores well.
- Maps need plan journals and plan questions (ADR 0068, steps 3 and 4), so
  those come first.
- Upstream changes to the skills don't arrive by themselves. Someone reads
  the difference and adapts it.

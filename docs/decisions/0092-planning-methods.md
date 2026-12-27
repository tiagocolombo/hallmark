# 0092. Planning methods: the PM and the Lead pick how to plan each request

Status: Accepted, 2026-12-26. Built so far, as part of 0068: `direct`, `whole`,
`questions` (H-0131: the PM asks in the same run, and never has to name the
method) and `slices` (H-0133: hall picks it from the estimate). Amends 0068, 0076, 0086. Part of the 0.4 plan
([docs/plans/v0.4.md](../plans/v0.4.md), section 1c).

## Context

Requests arrive at every level of detail. One is a full specification with
its edge cases. Another is "an app for my recipes". The PM and the Lead plan
them all the same way: one pass, with a few grooming questions (ADR 0068,
0076). That asks too much of the person who already said everything, and too
little of the one who hasn't decided yet: the stories look precise and are
guesses.

Good methods exist for each case, many of them in Matt Pocock's skills
([github.com/mattpocock/skills](https://github.com/mattpocock/skills), MIT).
No single one fits every request, so the choice is itself a planning
judgment.

For the least clear requests, his `wayfinder` is the best we found. It names
a **destination**, keeps a **map** of **decision tickets** with blocking
edges, works the **frontier** (the decisions that can be taken now), and
writes down the **fog** (what can't be asked precisely yet) instead of
slicing it. It uses his `grilling` (ask the
whole frontier in one round, each question with a recommended answer; look
facts up, never ask for them) and `domain-modeling` (settle the words).

These skills can't be mapped to the planner as they are (ADR 0038).
Wayfinder shows why:

- it's interactive, and a run of the PM or the Lead is headless;
- it creates issues, assigns them, pushes research branches and starts
  sub-agents, while read roles never write (ADR 0078);
- its map would live in GitHub issues or `.scratch/`, outside the journal;
- about half of its 12 KB is about operating a tracker, which hall does.

## Decision

**The PM and the Lead choose the method for each request from a short
catalog, by what the request leaves open. Hall loads only the chosen method
and checks the result.**

### The catalog

The PM chooses how to get to stories:

| Method | When | What happens | Drawn from |
| --- | --- | --- | --- |
| `direct` | the behaviour is spelled out, or memory fills the gaps | stories in the person's own words and detail; no questions | today's PM |
| `questions` | the goal is clear, and a few decisions are open | one round of questions, then stories | `grilling` |
| `map` | the open decisions depend on each other | rounds of questions on a map, then stories | `wayfinder`, `grilling`, `domain-modeling` |
| `prototype` | the open question is how it looks or behaves | the Designer's prototype, approved first (ADR 0075) | `prototype` |
| `research` | a fact is missing, not a decision | the Architect's read-only spike first | `research` |

The Lead then chooses how to build them:

| Method | When | Drawn from |
| --- | --- | --- |
| `whole` | one reviewable item, or a fold into open work | today's Lead |
| `slices` | too large for one review | `to-tickets` |
| `expand_contract` | a change that touches callers everywhere | `to-tickets` |

A repository can add its own method as a skill in `.hallmark/skills/` with a
line saying when it applies (ADR 0037).

### How the choice is made

- **By what's missing, not by length.** The PM looks for the goal, the
  behaviour someone can observe, the limits, and whether the open decisions
  depend on each other. A long request can be vague and a short one complete.
- **The lightest method that works.** Memory and the code are checked before
  anything counts as missing (ADR 0077). In doubt between two, the lighter
  one wins.
- **It costs nothing when the request is clear.** The PM's prompt carries
  only the catalog, a line for each method. For `direct` the same run returns
  the stories. Otherwise it returns `method` and `reason`, and hall starts
  the next run with that method's text.
- **It can change on the way.** Answers that open dependent questions turn
  `questions` into a `map`; a map whose fog clears early goes straight to
  stories. What's settled is kept. A plan changes method at most twice, then
  asks the person.
- **The person sees it and can overrule it.** The plan says which method was
  chosen and why ("You described the behaviour fully, so I have no
  questions"). `hall plan --method <name>` sets it, and in the web app it's
  *Just build it* or *Think it through first*. A person's choice stands:
  with *Just build it*, the PM fills each gap with a stated assumption, which
  the reviewer checks (ADR 0086).
- **Hall checks the choice.** An unknown method, or the PM's own `direct`
  with a story that has no criteria, falls back to `questions`.

The rest of this ADR describes `map`, the only method that needs something
new to store.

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

Rules 2, 3 and 4 hold for `questions` too.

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

### How the methods ship

- As Hallmark's own prompt packs (ADR 0078), one per method, used by the
  `pm` and `lead` roles and rendered for every engine.
- The ones drawn from Matt Pocock's skills are adaptations, so they aren't
  extensions (ADR 0038 keeps an author's text unchanged). Each credits him,
  names the upstream commit and carries the MIT notice, and the README
  credits them.
- Everyone gets them, with nothing to enable. The `mattpocock` extension stays
  as it is, and its `to-tickets` still serves the planner's slicing.

His `to-spec` and `triage` aren't in the catalog: stories with criteria are
the spec, and `triage` is a second state machine beside Hallmark's.

### Commands and records

- `hall plan --method <name> "<idea>"`; `hall plan P-3` shows the plan, its
  method and its map; `hall plan answer P-3 <n> "<answer>"` (ADR 0068)
  answers one question or decision; `hall plan apply P-3 [--partial]`.
- Plan events: `method_chosen { method, by, reason }` on every plan;
  `charted { destination, fog, out_of_scope }`,
  `decision_opened { n, title, question, type, after, recommended }`,
  `decision_settled { n, answer, by, sources }` and
  `decision_closed { n, reason }` for one ruled out or made pointless.
- `hall stats` reports, by method, planning cost, questions asked, and how
  often the desk had to amend the story afterwards, so a bad choice shows.
- Runs are booked to the plan, then to the issues it creates, so the receipt
  (ADR 0087) shows what planning cost. `[plan] map_max_usd` caps a map; at
  the cap the PM says what is still open and the person chooses.

## Consequences

- A detailed request goes straight to work, and a vague one gets the
  thinking it needs. The person never has to know the methods exist.
- A map takes longer than one pass and needs the person. `--partial` and
  *Just build it* are the ways out.
- **Choosing wrongly is the main risk:** too heavy, and small requests become
  interviews; too light, and the stories are guesses. The PM eval (ADR 0087)
  labels each request with its expected method and scores the choice before
  this ships.
- The methods arrive as what they need does. The choice, `direct` and `whole`
  work with today's planner. `questions`, `map`, `slices` and
  `expand_contract` need plan journals, plan questions and ordered items
  (ADR 0068, steps 3 to 5). `research` needs the Architect, and `prototype`
  the Designer. Until a method exists, it isn't in the catalog.
- Upstream changes to the skills don't arrive by themselves. Someone reads
  the difference and adapts it.

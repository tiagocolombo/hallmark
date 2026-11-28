# 0077. Project memory

Status: Accepted, 2026-11-28. Amends 0021, 0027, 0066. Part of the 0.4 plan
([docs/plans/v0.4.md](../plans/v0.4.md), section 2).

## Context

The Library (ADR 0021, 0027, 0066) keeps learnings: Markdown files with
frontmatter, searched with FTS5 or qmd, briefed to reviews within a token
budget, proposed by the Librarian and approved by the person. It remembers
how to *review* the repository. It doesn't remember the *product*: what it's
for, who uses it, what's built, how it's put together, or what the person
already decided. So the PM relearns the project on every request, by reading
the code or asking again, which makes the front door (ADR 0076) slow and
expensive.

## Decision

The Library becomes the project memory: layered Markdown entries, kept fresh
by the Librarian, briefed to every role.

### Layers

| Layer | Entries | Written by |
| --- | --- | --- |
| Product | `vision` (the brief, verbatim from onboarding), personas, glossary, constraints, non-goals | onboarding, the PM, the person |
| Features | one per feature: what it does, its stories, its main paths | the Librarian, after each item |
| Decisions | product decisions (the person's answers), technical decisions (design notes, ADRs) | the Librarian, the PM and the Lead with `remember` |
| Architecture | modules, entry points, data model, how things connect | the Librarian (bootstrap, then after each item) |
| Conventions and pitfalls | today's learnings: `rule`, `false-positive`, `map` | the Librarian, as today |
| History | what shipped: story → feature → files → PR | folded from the journal |

### Storage and freshness

- **One topic per file**, under `<git-common-dir>/hallmark/memory/`, local
  by default. `[memory] commit = true` keeps it in the repository through
  records items, as ADR 0066 does for the Library. Every version is kept
  under `history/`.
- Every entry has `sources` (items, commits, files) and `verified_at` (a
  commit). When a cited file changes on the base, the entry is marked
  **stale**, and the Librarian re-checks it on its next pass. A stale entry
  is briefed with a warning, or not at all for reviews.
- **Size caps.** Each entry has one. **Core memory** (vision, glossary, the
  feature index, the architecture summary) has a total cap of about 3k
  tokens, measured in M0, and is always briefed to the PM and the Lead. The
  Librarian merges and retires entries to stay under the caps.
- **The person stays in charge.** `[memory] auto_accept` names the kinds
  accepted on their own, and the rest wait in the inbox. A pinned entry
  stays in core memory. The person's edits are never overwritten: the
  Librarian proposes a change instead.

### Use

- **Briefings per role:** core memory first, then what matches the task
  (the request's words, the paths, the features, the related stories and
  answers), within the role's token budget. Each run records the entries it
  was briefed (`hall trace`, the receipt in ADR 0087).
- **The reviewer still reads the code.** Memory never replaces evidence in a
  finding.
- **Writing:** `hall memory remember <slug> "<text>"` lets an orchestrator
  write down a decision while a conversation is going (ADR 0086), journaled
  as `remembered`.
- **Bootstrap:** `hall memory bootstrap` has the Librarian read an existing
  repository once, in a read-only run, and propose architecture, feature and
  convention entries.
- **Search:** built-in FTS5 in 0.4.0, with filters by layer, kind, feature
  and path. `[memory] search = "hybrid" | "qmd"` comes in 0.4.x.
- **Commands:** `hall memory list|show|search|edit|pin|retire|review|
  bootstrap|stale|remember`. `hall library` stays as an alias for the
  learnings.

## Consequences

- The second request on a project is planned from memory, not by reading
  the code. That is M2's measure.
- Memory that's wrong is worse than none. Sources, `verified_at`, staleness,
  approval for kinds that aren't trusted, and visible briefings are there to
  catch it, and a wrong entry is fixed where it came from.
- The Library's learnings migrate as they are into the conventions and
  pitfalls layer. Nothing is lost, and `hall library` keeps working.
- The memory store grows a history directory. It is plain files, readable
  and editable outside hall.

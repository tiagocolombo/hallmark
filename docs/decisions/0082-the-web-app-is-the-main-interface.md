# 0082. The web app is the main interface

Status: Accepted, 2026-11-28. Amends 0052. Amended by 0100. Part of the 0.4 plan
([docs/plans/v0.4.md](../plans/v0.4.md), section 8).

## Context

`hall web` (ADR 0052) is a reader with actions: an embedded page on
localhost, with every action a hall command behind a token, Host checks and
an allowlist. The terminal app is a reader too (ADR 0022). 0.4 is for people
who never open a terminal, so the browser has to run everything: setup,
requests, grooming, the desk, previews, acceptance, memory, settings.
Developers expect a tracker that is fast and keyboard-first.

## Decision

The web app is the main interface. Its views and controls work like
Linear's, while its design, words and icons are Hallmark's own. It stays
local, embedded and offline.

- **Every call is still a hall command** (ADR 0052). The allowlist is
  derived, not kept by hand:
  - each command the page may call is tagged as web-safe in its clap
    definition;
  - the server allows exactly the tagged commands;
  - a test fails when the page calls an untagged command, or when a tagged
    one disappears.
- **Folders and publishing.** Folders are created only under the projects
  root or in a folder the person picked. Anything that publishes (GitHub)
  asks first. Keys are never returned to the page.
- **Live updates.** `GET /api/events` streams server-sent events from the
  journals and the run streams. The page reads the commands it needs when
  something changes. Model work (a desk reply, a plan) shows as in progress
  and streams in; a page never freezes on a model run.
- **Instant.** A change shows at once and is reconciled with the command's
  reply. When hall refuses it, the change rolls back with the error's
  `message`, and `next` becomes buttons.
- **Interaction:**
  - a command palette (Ctrl/⌘ K);
  - single-key shortcuts on the focused issue;
  - list and board views with grouping, ordering and filters;
  - a side panel to peek at an issue, and inline editing of priority, rank,
    labels and assignee;
  - a triage view.

  Saved views and bulk actions come in 0.4.x. The story and criteria are
  read-only on screen: changing them is a message to the desk (ADR 0076).
- **Screens in 0.4.0:** Home, Welcome, Issues, Triage, Plans, the Issue page
  (with the desk and the receipt, ADR 0087), Ask the factory, Memory, the
  Factory floor, Inbox, Agents and Settings.
- **Built with Preact and htm**, about 10 kB, vendored into
  `src/web/assets/` and embedded. Components need no compiler, a Rust
  project needs no Node, and the page works offline and on Windows.
- **Designed, not dumped.** Every result an agent produces reaches the
  person as a designed view, never as raw model text. Every empty state
  says what to do next.
- **Logins in the page.** Signing in to Claude Code or Antigravity CLI is a
  step in Welcome and on *Agents*, not a terminal instruction where hall can
  avoid one.

## Consequences

- The CLI stays the API, so agents and scripts keep everything the page can
  do, and snapshots still pin the contract.
- The page is a real application now. A tagged allowlist and its test keep
  its reach explicit as it grows.
- Vendored Preact must be updated by hand. It is small and stable, and
  updating it is an item like any other.
- Wider actions in the page widen what the token can do. Constrained paths,
  confirmation for publishing, and the existing token and Host checks bound
  it.

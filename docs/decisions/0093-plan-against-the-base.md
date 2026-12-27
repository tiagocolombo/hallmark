# 0093. Planning reads the base's latest commit

Status: Accepted, 2026-12-27. Amends 0024, 0090.

## Context

The Product Manager and the Lead ran in the main checkout (ADR 0024). On
another branch, behind the base, or with uncommitted changes, it misled them.

## Decision

They read the base's latest commit: `origin/<base>` when there is a remote,
the local branch otherwise. The repository map and the CLAUDE.md / AGENTS.md
headings come from that commit.

- A main checkout at that commit with nothing uncommitted serves as it is.
- Otherwise they read `<repo>-assay-base` in `assay_dir`, one per repository.
  It moves only when the base did, and not while a run is reading it.
- When it can't be made, they run in the main checkout as before.

The planning output says when what was read may not be the base's latest
commit: the fallback, an older commit another run was reading, or a main
checkout that changed during the runs. Planning never modifies the person's
main checkout.

## Consequences

- One more kept checkout, only in repositories that need it.
- A run that starts while another reads an older commit plans from that commit
  rather than waiting.

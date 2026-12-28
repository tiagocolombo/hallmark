---
id: L-0196
kind: map
scope: ["src/condense/**", "tests/condense.rs", "tests/fixtures/output/**", "tests/snapshots/condense__*.snap"]
source: ["H-0076"]
status: accepted
used: 0
---
# src/condense/ is a pure, library-only output condenser: a per-family filter (cargo, pytest, jest/vitest, go, generic) runs over text, with evidence commands passed through and small output returned verbatim.

mod.rs picks a filter from the command, returns the raw text unchanged for evidence commands (git diff, git show, git log, hard-wired and extendable only) and for output under 60 lines or 2 KB, and falls back to verbatim when condensing would not shrink the text. Nothing calls it yet; the hall run and gate commands are a later item. Reviews should check filters against the fixture logs and snapshots in tests/fixtures/output and tests/snapshots, which pin each family's output.

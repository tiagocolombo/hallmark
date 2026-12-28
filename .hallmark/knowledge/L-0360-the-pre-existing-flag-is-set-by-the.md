---
id: L-0360
kind: map
scope: ["src/findings.rs", "src/assayer/verdict.rs", "src/assayer/prompt.rs"]
source: ["H-0099"]
status: accepted
used: 0
---
# The pre_existing flag is set by the reviewer, kept out of approval counts in findings.rs, and read inline by each renderer.

Ledger::open_counts in findings.rs skips pre-existing findings, so the approval rule ignores them, while sorted_open lists them last with a note for the fixer. The report, review comment, export, history, now view, TUI, web app, librarian digest and gazette each check the flag on their own, with no shared helper. Use this list to find every surface a change to the flag must reach.

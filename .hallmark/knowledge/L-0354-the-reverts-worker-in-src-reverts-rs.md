---
id: L-0354
kind: map
scope: ["src/reverts.rs", "src/index.rs", "src/commands/status.rs"]
lens: correctness
source: ["H-0101"]
status: accepted
used: 0
---
# The reverts worker in src/reverts.rs records a shipped PR's revert on the base as a reverted event, which feeds the inbox, status, stats and the librarian's incident pass.

The worker reads origin's base at most every ten minutes and looks for a newer commit that reverts a PR merged within the window. A match appends a reverted event under the journal lock. The item folds it, the index lists it as an escalation inbox entry with a follow-up action, status explains it, and the librarian's second pass asks the incident question. Check every link in that chain when the reverted event changes.

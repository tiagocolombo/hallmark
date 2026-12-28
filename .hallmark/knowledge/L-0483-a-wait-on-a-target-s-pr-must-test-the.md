---
id: L-0483
kind: rule
scope: ["src/commands/apply.rs", "src/commands/new.rs"]
lens: correctness
source: ["H-0130/F9"]
status: accepted
used: 0
---
# A wait on a target's PR must test the pull request is open, because the closed item state can be reached while its PR is still open.

is_terminal treats a closed item as over, but a shipped item's pull request can still be open. A merge fallback or follow-up that decides to wait on, or skip, its target must check the PR state, as the delivery watch does, and not the item state alone. This was still open when the item was approved, so check the fix before relying on it.

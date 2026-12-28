---
id: L-0386
kind: rule
scope: ["src/commands/eval.rs"]
lens: correctness
source: ["H-0105/F6", "H-0105/F7"]
status: accepted
used: 0
---
# Eval cases must be filtered for eligibility before --limit, and a case skipped for its fork point must say so.

Items without a Verdict event, and replays whose reviewed commit is its own fork point after a merge-commit merge, are not valid cases. Dropping them after truncation makes the count wrong, and a silent skip makes an unrelated miss look like a reviewer failure. Filter first, name the skip reason in the reply, and refuse a named item that cannot be replayed. Fork-point checks should use origin's base, not the local branch.

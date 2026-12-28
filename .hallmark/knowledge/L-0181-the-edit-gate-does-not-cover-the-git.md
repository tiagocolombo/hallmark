---
id: L-0181
kind: map
scope: ["src/hooks.rs", "src/gate.rs", "docs/decisions/0045-the-gate-verifies-the-note.md"]
lens: security_tenancy
source: ["H-0065/F1"]
status: accepted
used: 0
---
# The edit gate does not cover the git common dir, so Edit and Write can still append a hallmarked line to a journal under .git/hallmark; the push gate's journal check is the only backstop.

Repo::contains returns false for paths inside the git common directory, so the edit gate never decides on writes to .git/hallmark/items/*/events.jsonl. An agent with bypassed permissions could append a hallmarked event and a matching note, and the push gate would accept both. ADR 0045 names this as the remaining gap, so a change to the edit gate or the journal should be checked against that gap.

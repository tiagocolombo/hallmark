---
id: L-0179
kind: rule
scope: ["src/hooks.rs", "src/stamp.rs"]
lens: security_tenancy
source: ["H-0065/F1"]
status: accepted
used: 0
---
# The push gate must verify the hallmark note on HEAD by parsing it with stamp::verify and checking it against the item's journal, never by testing that the note is non-empty.

A note written with `git notes` by any agent can be forged, so a non-empty check proves nothing. check_push should deny unless the note parses, has version 1, names HEAD's sha, and the named item's journal records a Hallmarked event at that sha. Each failure should return GATE_DENIED with a message naming which check failed. A review can test this by forging a note and confirming the push is denied.

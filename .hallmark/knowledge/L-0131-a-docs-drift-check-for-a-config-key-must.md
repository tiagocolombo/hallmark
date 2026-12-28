---
id: L-0131
kind: rule
scope: ["tests/docs.rs"]
lens: evidence
source: ["H-0049/F1"]
status: accepted
used: 0
---
# A docs drift check for a config key must match the full dotted key path, not only its last segment, because a common last word already in the prose lets a missing key pass.

The settings check in tests/docs.rs passed for library.dir although docs/configuration.md never documents it, since the word "dir" appears in unrelated prose. The same gap applies to any key whose last segment is a common word such as model, daily, review, fix, ship, mode, base or update. When a change adds or edits such a check, a missing key must still fail even when its last word appears elsewhere in the file. Status when recorded: the finding was still open at the close of H-0049, so confirm it is fixed before relying on this as a settled rule.

---
id: L-0102
kind: rule
scope: ["src/commands/config.rs", "src/commands/wizard.rs"]
lens: correctness
source: ["H-0038/F1", "H-0038/F8"]
status: accepted
used: 0
---
# A repo .hallmark.toml [notify] table replaces the user's whole notify table, so notify.* writes must target the file whose table is in effect, and clearing a repo table must not reveal the user's channels.

Config set on a notify.* key must not default to the repo file when the user config holds the channels and the repo has no [notify] table. Otherwise one key written to the repo silently drops the user's phone channel. Removing the last key of a repo [notify] table has the same effect, because the user's channels take over again, so the wizard must write an explicit replacement value (such as desktop) when it empties that table. Check both routing and removal when notify keys change.

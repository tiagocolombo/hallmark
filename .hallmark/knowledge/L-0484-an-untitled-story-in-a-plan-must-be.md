---
id: L-0484
kind: rule
scope: ["src/commands/apply.rs"]
lens: correctness
source: ["H-0130/F6"]
status: accepted
used: 0
---
# An untitled story in a plan must be named from its request's first line, as hall new does, never left blank.

The product manager's schema allows an empty title, and the title helper returned an empty string, so the item was listed without a name. Use the same name helper that headings use, and test a story with an empty title.

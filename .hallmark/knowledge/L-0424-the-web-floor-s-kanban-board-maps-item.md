---
id: L-0424
kind: map
scope: ["src/web/assets/app.js", "src/commands/mod.rs", "tests/web.rs"]
source: ["H-0116"]
status: accepted
used: 0
---
# The web floor's Kanban board maps item states to stage columns in app.js and reads closed-item data from status --all.

The Kanban view is a read-only switch on the floor: the stage predicates live in the PHASES list and kanbanHtml in app.js, with awaiting_you in Development and escalated in Fixing. Shipped is closed plus the watched flag, and Merged today uses delivered_at; the page reads hall status --all only while Kanban is shown. Because the page has no JS harness, tests/web.rs pins these predicates and the saved view by string match, so a change to one must update that test.

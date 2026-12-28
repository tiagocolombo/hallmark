---
id: L-0316
kind: rule
scope: ["src/gazette/page.rs"]
lens: correctness
source: ["H-0091/F5"]
status: accepted
used: 0
---
# Gazette byline and kicker text must claim only what the item's events show: the librarian line only when there is prose, and Shipped only when a PR exists.

A page printed before the librarian ran said it was written up by the librarian, and an item closed by a local merge with no PR was labelled Shipped and timed to a pull request. Check each byline, kicker and duration phrase against the events that produce it, and add a test for the no-prose and no-PR cases. The round-2 reviewer left this open because no test pinned the wording.

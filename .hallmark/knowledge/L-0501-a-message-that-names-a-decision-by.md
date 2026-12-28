---
id: L-0501
kind: rule
scope: ["src/slices.rs", "src/plans.rs"]
lens: correctness
source: ["H-0133/F7"]
status: accepted
used: 0
---
# A message that names a decision by number must be written after renumbering, and must name the story by its title, not the decision number.

Cutting a story renumbers the decisions after it, so a message written earlier names the wrong decision. A test should check the story named in a message after a cut, using titles that differ from each other.

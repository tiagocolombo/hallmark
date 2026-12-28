---
id: L-0535
kind: rule
scope: ["plugin/skills/hallmark/SKILL.md", "docs/how-it-works.md", "docs/DESIGN.md"]
lens: repo_rules
source: ["H-0141/F3", "H-0141/F8"]
status: accepted
used: 0
---
# When autopilot changes what a backlog item does, the skill and docs that say a backlog item is not built must change in the same change.

Prose that tells an agent a backlog note is parked, not built, or has no worktree becomes false once the daemon starts backlog items on its own. Check the agent skill and the how-it-works and DESIGN pages for such wording whenever the start rule or autopilot level changes. The prose cannot be pinned by a test, so it is checked by reading.

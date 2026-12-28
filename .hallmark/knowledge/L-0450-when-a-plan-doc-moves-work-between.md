---
id: L-0450
kind: rule
scope: ["docs/plans/**", "docs/decisions/**"]
lens: repo_rules
source: ["H-0126/F1", "H-0126/F2", "H-0126/F3"]
status: accepted
used: 0
---
# When a plan doc moves work between milestones, every section that names that work must move with it.

A milestone plan repeats the same scope in several places: the per-milestone sections, the command contract by release, the tracker table, the cut line, the intro and the numbered decisions. A change that moves a command or step to a later release must update all of them in the same change, and the status words (proposed, accepted) must agree with the ADR they cite. Tell a miss by reading each section for the moved item and checking it names the same release and state.

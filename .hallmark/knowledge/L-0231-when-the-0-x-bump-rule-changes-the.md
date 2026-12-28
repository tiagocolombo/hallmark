---
id: L-0231
kind: rule
scope: ["release-plz.toml", "CONTRIBUTING.md", "CHANGELOG.md", "docs/decisions/0035-semver-from-conventional-commits.md", "docs/decisions/0040-a-version-for-every-merge.md"]
lens: repo_rules
source: ["H-0081/F1"]
status: accepted
used: 0
---
# When the 0.x bump rule changes, the superseded ADR 0035 must get a status pointer and its 'feat bumps the minor' line corrected, not only ADR 0040 and the release-plz comment.

ADR 0035 states that a feat bumps the minor version, and it was linked from CONTRIBUTING. The 0.x rule differs (a feat bumps the patch until 1.0), and ADR 0040 describes that. A change to the bump rule must update 0035's status or add a pointer to 0040, and correct the stale line, so a reader who lands on 0035 gets the current rule. Check the release-plz.toml comment, CONTRIBUTING and ADR 0035 together.

---
id: L-0456
kind: rule
scope: ["src/findings.rs", "docs/DESIGN.md", "plugin/skills/principal-review/SKILL.md"]
lens: repo_rules
source: ["H-0129/F2"]
status: accepted
used: 0
---
# A change to a review lens's meaning must also update the lens doc comments in src/findings.rs, since hall schema verdict-input prints them.

The Lens enum's doc comments in src/findings.rs are the text that hall schema verdict-input shows to someone recording a verdict by hand, and they repeat the lens table in DESIGN.md and the principal-review skill. When a lens gains or changes what it covers, update the comment on that variant in the same change. A reviewer can tell by comparing the variant's comment with the DESIGN.md row for the same lens.

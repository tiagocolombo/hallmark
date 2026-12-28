---
id: L-0429
kind: rule
scope: ["plugin/skills/hallmark-setup/SKILL.md", "docs/install.md", "docs/configuration.md"]
lens: repo_rules
source: ["H-0118/F9"]
status: accepted
used: 0
---
# Docs that tell a person to set a defaulted list must say the value they set replaces the default.

Setting a list key such as sandbox allow_read replaces all of its defaults, so a person who adds one cache silently loses the toolchains. Docs and skills that give such an example must say so and tell the reader to add to the default list instead. Check any new setup example against the default it changes.

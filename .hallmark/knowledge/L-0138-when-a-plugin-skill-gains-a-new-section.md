---
id: L-0138
kind: rule
scope: ["plugin/skills/**"]
lens: repo_rules
source: ["H-0052/F5"]
status: accepted
used: 0
---
# When a plugin skill gains a new section, its frontmatter description must name that topic, or Claude Code will not load the section for requests about it.

Skills are selected by their description, so a new section such as extensions guidance inside hallmark-setup is invisible for the requests it was written for if the description lists only the older topics. Review any added section in plugin/skills/*/SKILL.md and check that the description names its subject in words a person would use. This is checked by reading the frontmatter against the body, not by a test.

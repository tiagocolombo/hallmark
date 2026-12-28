---
id: L-0125
kind: map
scope: ["src/skills.rs", "src/assayer/prompt.rs", "src/fixer.rs", "src/hooks.rs", "src/commands/doctor.rs", "src/builder.rs"]
lens: first_principles
source: ["H-0047", "H-0142/F9"]
status: accepted
used: 0
---
# Repo skill overrides, read from the base commit through skills::read, also feed the Builder's prompt, so a build follows the repo's own development rules.

A repo keeps development rules in .hallmark/skills/hallmark/SKILL.md, and the reviewer, fixer and session hooks already read it. The Builder's prompt must include the same base-branch skill, or every unattended build ignores those rules without a word. A test should assert the skill's text reaches the Builder's prompt.

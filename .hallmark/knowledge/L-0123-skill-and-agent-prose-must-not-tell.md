---
id: L-0123
kind: rule
scope: ["plugin/skills/hallmark/SKILL.md", "plugin/skills/hallmark-fix/SKILL.md", "plugin/agents/fixer.md", "plugin/agents/principal-engineer.md"]
lens: correctness
source: ["H-0045/F4"]
status: accepted
used: 0
---
# Skill and agent prose must not tell parallel parts or fixers to check a test by git stash, because refs/stash is shared by every worktree of the repo.

Parts running in sibling worktrees at the same time each stash and pop the same refs/stash, so one part can pop another part's code. Prose that asks for a test to be shown failing against old code should say to write the test first, or to break the line in place and restore it. Any new skill or agent text that mentions stash as a way to check a failing test should be flagged.

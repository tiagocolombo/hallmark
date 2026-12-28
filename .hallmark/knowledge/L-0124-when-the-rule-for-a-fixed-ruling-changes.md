---
id: L-0124
kind: rule
scope: ["plugin/agents/fixer.md", "plugin/skills/hallmark-fix/SKILL.md", "docs/decisions/0036-test-first-review.md"]
lens: correctness
source: ["H-0045/F5"]
status: accepted
used: 0
---
# When the rule for a fixed ruling changes, the fixer agent, the fixer skill and ADR 0036 must change in the same commit, since they state the rule independently.

The fixer prompt and hallmark-fix skill each say a fix without a failing test stays open, which contradicts the reviewer's exception for fixes no test can pin. Review any change to the reviewer's fixed-ruling condition by checking the fixer prompt, the fixer skill and the ADR for the same claim. This finding was still open when the item closed, so a later review should check whether it was resolved.

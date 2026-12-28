---
id: L-0121
kind: rule
scope: ["plugin/agents/principal-engineer.md", "plugin/skills/principal-review/SKILL.md", "docs/decisions/0036-test-first-review.md"]
lens: evidence
source: ["H-0045/F1", "H-0045/F2"]
status: accepted
used: 0
---
# A reviewer may rule a fix fixed only with a failing test for correctness or evidence findings, and fixes no deterministic test can pin are ruled by reading.

The test-first method in principal-engineer.md and principal-review/SKILL.md asks for a failing test only on correctness and evidence findings. Repo_rules and first_principles fixes, such as a helper swap or a restored CLAUDE.md rule, change no behaviour a test could fail on, so the reviewer must not demand a test for them. Fixes that no deterministic test can pin, such as CI workflow edits or wording in a plugin skill, may also be ruled fixed by reading, provided the review says why no test could fail without the fix. Check that the agent prompt and the method state the same condition.

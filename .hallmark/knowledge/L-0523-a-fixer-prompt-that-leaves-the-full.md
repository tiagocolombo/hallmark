---
id: L-0523
kind: rule
scope: ["src/fixer.rs", "plugin/agents/fixer.md", "plugin/skills/hallmark-fix/SKILL.md"]
lens: correctness
source: ["H-0154/F1"]
status: accepted
used: 0
---
# A fixer prompt that leaves the full suite to the checks must still tell the fixer to run the suite when no gates are configured.

Checks run only the configured gates, so with gates = [] they run nothing and the suite never runs. Any wording that defers the full test run to Hallmark's checks needs a no-gates fallback that says to run the project's tests itself. To tell: compare the no-gates branch of the fixer prompt with the agent and skill text, and check that a repo with empty gates still gets a full run somewhere.

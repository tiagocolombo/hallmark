---
id: L-0201
kind: rule
scope: ["docs/commands.md", "plugin/skills/principal-review/SKILL.md", "src/repo.rs"]
lens: security_tenancy
source: ["H-0067/F3"]
status: accepted
used: 0
---
# The hall verdict actor gate is a guardrail, not a guarantee, because the actor is read from the environment that the agent controls.

An agent can set HALL_ACTOR=you or HALL_ACTOR=assayer itself and pass the gate, so the reviewer should not treat a bypass by env as a new defect beyond the docs. Any doc or skill text on hall verdict must say it is a guardrail, not a hard guarantee, and must not claim agents cannot record a verdict. Flag docs that promise otherwise.

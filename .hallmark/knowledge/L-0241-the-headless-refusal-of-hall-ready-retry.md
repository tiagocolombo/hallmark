---
id: L-0241
kind: rule
scope: ["src/repo.rs", "src/resume.rs"]
lens: correctness
source: ["H-0067/F9"]
status: accepted
used: 0
---
# The headless refusal of hall ready, retry and drop must be limited to the fixer actor, because resumed dev sessions also run headless with HALL_ACTOR=agent.

resume.rs sets HALL_HEADLESS=1 and HALL_ACTOR=agent for resumed dev sessions, and the hallmark skill tells those sessions to run hall ready, drop and retry for the human. A check of headless() alone would refuse them. Each refusal needs a test that fails if the fixer condition is widened to any headless run, and the test must cover an agent-actor headless run that is allowed.

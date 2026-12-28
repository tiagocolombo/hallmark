---
id: L-0401
kind: rule
scope: ["src/fixer.rs"]
lens: first_principles
source: ["H-0112/F3"]
status: accepted
used: 0
---
# Findings claimed fixed but still waiting on checks must keep their title, scenario and suggested fix in the fixer prompt, not shrink to bare IDs.

When a fixer's commit that claims a finding also breaks a check, the next fixer run is repairing its own change and needs the finding's detail to do it. Showing only the numbers removes the context the repair needs. Test that the prompt for a failing-checks retry still contains the title and scenario of each pending finding.

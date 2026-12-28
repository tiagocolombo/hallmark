---
id: L-0333
kind: rule
scope: ["docs/DESIGN.md", "docs/design.html", "CLAUDE.md", "docs/commands.md"]
lens: repo_rules
source: ["H-0094/F6"]
status: accepted
used: 0
---
# When a command starts prompting a person, the agent contract in DESIGN.md and the design page must name that exception, since they say commands never prompt.

DESIGN.md's agent contract and the design page stated that Hallmark never prompts, and that became false once hall init and the first hall setup asked on a terminal. Check the contract sections, and CLAUDE.md's line about commands never prompting, whenever an interactive path is added, and link the decision record that allows it.

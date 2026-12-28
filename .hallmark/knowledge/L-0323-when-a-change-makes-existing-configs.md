---
id: L-0323
kind: rule
scope: ["docs/install.md"]
lens: repo_rules
source: ["H-0092/F7", "H-0118/F12"]
status: accepted
used: 0
---
# When a change makes existing configs refused or gates fail, or a recommended sandbox entry becomes unsafe, the install upgrade notes must say so.

Existing configs keep loading after a default or doc example changes, so nothing prompts the person to update them. If an entry the docs used to recommend, such as a broad cargo directory in allow_write, is now a risk, the upgrade notes must name it and say what to remove. Check the upgrade section against both the refused-config case and the unsafe-entry case.

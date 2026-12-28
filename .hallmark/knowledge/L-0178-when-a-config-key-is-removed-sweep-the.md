---
id: L-0178
kind: rule
scope: ["docs/design.html", "docs/DESIGN.md", "docs/configuration.md"]
lens: repo_rules
source: ["H-0069/F1"]
status: accepted
used: 0
---
# When a config key is removed, sweep the prose of docs/design.html for claims that the key is a setting, not only its defaults block.

Removing a key from the defaults block of docs/design.html is not enough: prose further down the page can still say the key is a setting (H-0069 left 'The reviewer and fixer commands are settings too' after deleting the reviewer default). Search the page for the key name and for phrases like 'settings too' or 'commands are settings' before approving a removal. A stale claim sends readers to set a key that is silently ignored.

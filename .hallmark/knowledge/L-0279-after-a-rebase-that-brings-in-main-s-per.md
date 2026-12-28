---
id: L-0279
kind: rule
scope: ["docs/configuration.md", "README.md", "docs/design.html"]
lens: repo_rules
source: ["H-0068/F15"]
status: accepted
used: 0
---
# After a rebase that brings in main's per-run budget defaults, re-read the Budgets prose in docs/configuration.md, because it can still say role tables have no caps.

A rebase can make a sentence about budgets false without touching its lines: a rewritten [budget] comment or new role max_usd defaults on main leave the older Budgets paragraph describing a world with no role caps and only daily and per_item accepting none. Check every claim about which keys have defaults and which accept none against src/config.rs after such a rebase. The reviewer can tell it held when the paragraph lists each key that has a default and each key that accepts none, matching the code.

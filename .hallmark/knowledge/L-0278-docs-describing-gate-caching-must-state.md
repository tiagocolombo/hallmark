---
id: L-0278
kind: rule
scope: ["docs/how-it-works.md", "docs/configuration.md"]
lens: repo_rules
source: ["H-0071/F6"]
status: accepted
used: 0
---
# Docs describing gate caching must state that every gate before one that runs also runs, not that a passed gate is never rerun on the same tree.

The gate cache serves only the gates after the last one that must run, so a passing gate can run again on an unchanged tree. Any sentence saying a passed gate is never run again on the same tree is now wrong and misleads users about setup or side-effect gates. When the cache rules change, check the how-it-works and configuration sections on gate caching against the code's forced-run behaviour.

---
id: L-0289
kind: rule
scope: ["README.md", "docs/index.html", "docs/design.html", "docs/how-it-works.md"]
lens: repo_rules
source: ["H-0086/F4"]
status: accepted
used: 0
---
# Docs that describe the merge queue or the merger must say it runs only with [merge] mode set to auto, since the default is off.

A fresh setup does not merge shipped PRs, so captions and alt text that say shipped PRs wait in the merge queue until the merger merges them describe a setup most people do not have. Check each merger sentence against the default in src/config.rs; qualify it with 'with the merger on' or the equivalent when it describes a merge happening.

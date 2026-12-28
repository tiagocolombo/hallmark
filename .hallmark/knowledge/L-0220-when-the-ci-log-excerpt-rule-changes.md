---
id: L-0220
kind: rule
scope: ["docs/decisions/0047-a-ci-fix-clears-when-ci-goes-green.md", "src/gh.rs"]
lens: repo_rules
source: ["H-0078/F7"]
status: accepted
used: 0
---
# When the CI log excerpt rule changes, update ADR 0047 decision 4 and the log_excerpt doc comment in the same change, since both state the rule.

ADR 0047 and the log_excerpt doc comment restate the excerpt priority and the advice for holds. After several rounds of code changes they still described the old rule, and the review flagged them as stale. Check that the ADR text, the doc comment and the code agree before the change is shipped.

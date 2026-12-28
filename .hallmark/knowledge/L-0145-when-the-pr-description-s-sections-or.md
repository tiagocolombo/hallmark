---
id: L-0145
kind: rule
scope: ["plugin/skills/principal-review/SKILL.md", "plugin/skills/hallmark/SKILL.md", "plugin/skills/hallmark-setup/SKILL.md", "src/findings.rs", "src/commands/record.rs", "src/config.rs", "docs/DESIGN.md", "docs/design.html", "docs/how-it-works.md", "docs/configuration.md", "README.md"]
lens: repo_rules
source: ["H-0053/F6", "H-0097/F1"]
status: accepted
used: 0
---
# When the PR description's sections or destination change, sweep every agent skill, schema text, config help and doc page for the old wording.

Descriptions such as 'What, Why and How', 'minors ride along into the PR body' or 'the review goes in the PR body' appear in skills, config doc comments served by hall config and schema, the README, the design HTML and the markdown docs. Grep for the old section names and for 'PR body' and 'pull request body', and check each design HTML hit by line. A change that fixes the markdown can leave a stale sentence in the HTML or in a config help string.

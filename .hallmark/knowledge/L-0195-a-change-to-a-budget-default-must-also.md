---
id: L-0195
kind: rule
scope: ["src/config.rs", "docs/configuration.md", "README.md", "docs/design.html", "plugin/skills/hallmark-setup/SKILL.md", "tests/snapshots/config__config_keys.snap"]
lens: repo_rules
source: ["H-0068", "H-0070", "H-0073", "H-0073/F6"]
status: accepted
used: 0
---
# A change to a budget default must also update the doc comment on the config key, since hall config get and hall schema config print that comment as the help text, and the setup skill and DESIGN.md quote the same number.

The round-4 fix moved the review default to $6 but left the $3 in the doc comment, so hall config get reported a value and help text that disagreed. Grep every quoted default (config, snapshots, setup skill, DESIGN.md, design.html) when one changes, not only the table in configuration.md.

---
id: L-0283
kind: rule
scope: ["src/merger.rs", "src/index.rs"]
lens: operability
source: ["H-0085/F12", "H-0085/F14"]
status: accepted
used: 0
---
# Merger hints that tell a person to merge by hand must print the repo's configured merge command, not a hardcoded squash/admin command, and must explain every placeholder they tell the person to fill, including {pr_head}.

Repos differ on merge flags and admin rights, so a hardcoded gh pr merge invocation fails there. The base_red text and the queue reason should expand the configured merge.command. When the default command contains a placeholder such as {pr_head} that the person must fill, the hint must say what it is, or the command is refused as an invalid commit.

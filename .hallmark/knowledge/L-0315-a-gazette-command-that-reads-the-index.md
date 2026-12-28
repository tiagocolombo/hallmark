---
id: L-0315
kind: rule
scope: ["src/commands/gazette.rs"]
lens: repo_rules
source: ["H-0091/F7"]
status: accepted
used: 0
---
# A Gazette command that reads the index must call require_init before opening it, or an uninitialized repo gets INTERNAL instead of NOT_INITIALIZED.

hall gazette --list skipped the init check, so Index::open failed on a missing sqlite file and the reply suggested nothing useful. Commands that read the index, such as hall history, call repo.require_init first. Check any new Gazette path that reaches the index against that rule.

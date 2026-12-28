---
id: L-0190
kind: rule
scope: ["src/runner.rs", "src/budget.rs", "src/commands/budget.rs"]
lens: correctness
source: ["H-0073/F3"]
status: accepted
used: 0
---
# Any user-facing config table or key name built from a run role must go through budget::table_key, because the reviewer role is configured as [budget.review] and the fixer role as [budget.fix].

Role::as_str gives names such as reviewer and fixer, which the config does not read. A hold message or hint that uses the role string sends the user to a table that has no effect, and the config accepts unknown keys silently, so nothing warns them. Check that new hints and errors call the mapping helper.

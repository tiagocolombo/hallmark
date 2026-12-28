---
id: L-0194
kind: rule
scope: ["src/settings.rs", "src/commands/budget.rs"]
lens: operability
source: ["H-0068/F3", "H-0068/F4"]
status: accepted
used: 0
---
# A not-a-cap or refusal hint may offer a keyword only for the keys that accept it, and each key class needs its own test of that hint.

settings.rs builds the per-key refusal text for config set on cap keys, and only budget.daily and budget.per_item accept none. Offering none for role caps sends an agent into a refused retry loop, so the hint must follow the key's accepted values. The existing wizard test checks only one phrase, so a test must assert the hint text for a role cap key and for a daily key separately, or reverting the per-key branch passes.

---
id: L-0133
kind: map
scope: ["src/extensions.rs", "src/commands/extensions.rs", "extensions/**"]
source: ["H-0052", "H-0072"]
status: accepted
used: 0
---
# Extension catalog skills can name a trigger per role, and prompt_for inlines only the skills whose trigger holds.

Each skill in a vendored extension pack can declare a `when` trigger for a role: GateFailed (inlined only when a gate failed) or Lens (inlined only when an open finding has that lens). The fixer's Context is built from the same failing checks it renders and from the ledger's open findings, so the trigger is evaluated per run rather than per round. Skills with no trigger, such as the reviewer's code-review method, are inlined on every run. Reviewer and planner callers still use the untriggered prompt path, so a change to trigger logic must check both paths.

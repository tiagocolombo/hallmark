---
id: L-0332
kind: rule
scope: ["src/commands/init.rs", "src/commands/setup.rs", "src/commands/wizard.rs", "tests/**"]
lens: evidence
source: ["H-0094/F1", "H-0094/F2"]
status: accepted
used: 0
---
# A test of when a command prompts, or of what an interactive init writes, must reach the wizard branch, because integration tests have no terminal and so never take it.

Integration tests run without a terminal, so the can-ask check is always false there, and unit tests that call the wizard directly skip the decision in the command. Test the pure decision functions (wizard asks and first_run) with a table that covers --defaults, first run, an already set-up machine, --interactive and no terminal. Also test that init with a non-empty answer plan writes those answers, so deleting the write loop fails a test.

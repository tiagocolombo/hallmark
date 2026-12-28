---
id: L-0334
kind: map
scope: ["src/commands/wizard.rs", "src/commands/init.rs", "src/commands/setup.rs"]
lens: first_principles
source: ["H-0094"]
status: accepted
used: 0
---
# The setup wizard decides whether to ask through wizard::asks and wizard::first_run, and hall init asks only when no .hallmark.toml exists, so hints must not tell people init will ask again.

Ask::INIT and Ask::SETUP pick the prompt for each command. The walk writes answers through settings::edit, and init applies them through write_initial. --defaults, a non-terminal, or an existing config each skip the questions and write the defaults. Because init never asks once the repo file exists, the skip message points people to hall setup --interactive instead.

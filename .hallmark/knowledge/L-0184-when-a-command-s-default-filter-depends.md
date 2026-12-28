---
id: L-0184
kind: rule
scope: ["src/commands/status.rs", "src/cli.rs"]
lens: repo_rules
source: ["H-0074/F2"]
status: accepted
used: 0
---
# When a command's default filter depends on the mode, such as the headless default of hall log, the hall schema text and the --kind help must state that default and how to lift it, matching what the code does.

A headless hall log returns only verdict, fix_submitted and checks unless --kind is passed, and an agent reads hall schema to learn what it can ask for. Schema text that says only one value lifts the default makes the command look narrower than it is. Keep the kinds doc comment, the --kind help in src/cli.rs and the tested behaviour in tests/cli.rs saying the same thing. Tell by comparing the three when a default changes.

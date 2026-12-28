---
id: L-0183
kind: rule
scope: ["plugin/agents/principal-engineer.md", "src/delivery.rs", "src/assayer/prompt.rs", "src/commands/status.rs"]
lens: first_principles
source: ["H-0074/F1"]
status: accepted
used: 0
---
# A reviewer agent told to read history with a narrowed kind filter must be given the kinds the round depends on, including the kinds a headless default hides, such as PR comments, CI failures, questions and answers.

Headless `hall log` returns only verdict, fix_submitted and checks unless the caller passes `--kind`, so any agent doc that sends the reviewer to `hall log` must name the kinds the review needs, not just the verdict set. A ban on `--kind all` in the agent file is a finding because it hides the PR comments and answered questions a round may depend on. Check the command the agent is given against the event kinds the round actually folds.

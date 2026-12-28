---
id: L-0437
kind: map
scope: ["src/commands/project.rs", "src/commands/init.rs"]
source: ["H-0120"]
status: accepted
used: 0
---
# The project registry is repos.json, with entries read through init's Registry; hall init registers a repo, while project new and add set it up without registering.

RegisteredRepo carries origin, target, autopilot, memory and created_at, with serde defaults of added, github, assisted, local for old entries. Registry load and save live in init.rs and register() keeps existing entries. project.rs calls the setup routine with a flag that says whether to register, and project new registers only after its first commit. Reviewers should check both paths when either changes.

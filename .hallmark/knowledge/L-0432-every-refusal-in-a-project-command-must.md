---
id: L-0432
kind: rule
scope: ["src/commands/project.rs"]
lens: correctness
source: ["H-0120/F1", "H-0120/F4"]
status: accepted
used: 0
---
# Every refusal in a project command must run before any file is written, and the registry entry must be the last write.

hall project add and new run the hall init setup, which writes files and can register the repository. A name clash or a half-finished run found after that point leaves a duplicate entry or an unfinishable project. Check the name and folder first, call setup without registering, and register only once the first commit has succeeded. A test should show a refused add leaves no config file and one registry entry.

---
id: L-0403
kind: rule
scope: ["docs/DESIGN.md", "src/runner.rs"]
lens: repo_rules
source: ["H-0112/F4"]
status: accepted
used: 0
---
# A new --add-dir read grant for a headless run must be recorded in the DESIGN Confinement section and the sandbox ADR in the same change.

The Confinement text says file tools read only inside the run's directories, so a grant beyond the worktree changes a claim readers rely on. The change must state the condition under which the grant is added and which write blocks apply. Docs cannot be pinned by tests, so check by reading the diff against the Confinement section.

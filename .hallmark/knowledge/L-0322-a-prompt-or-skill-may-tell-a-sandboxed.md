---
id: L-0322
kind: rule
scope: ["src/fixer.rs", "plugin/skills/hallmark-fix/SKILL.md"]
lens: security_tenancy
source: ["H-0092/F6", "H-0112/F4"]
status: accepted
used: 0
---
# A prompt or skill may tell a sandboxed agent to Read a path outside its allowed directories only when the run's grant covers that path.

The fixer may read the item's checks/ directory only when a run has failing checks, because only then does allow_read_dir add it with --add-dir. Any instruction to Read that path must name that condition. Other paths under the git common dir stay out of reach, and an instruction to read them is a finding.

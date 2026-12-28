---
id: L-0207
kind: false-positive
scope: ["src/assayer/mod.rs", "src/config.rs"]
lens: correctness
source: ["H-0070/F3"]
status: accepted
used: 0
---
# Do not flag an unlimited gate (timeout 0s) for losing its lease during the run as new: [budget.review] timeout = 0s already had the same gap on main, and periodic lease renewal inside run_gate is a separate change.

A gate with timeout 0s is unlimited, so longest_gate_secs counts it as 0 and the lease can lapse mid-gate, letting a second assayer start in the same checkout. The fixer showed this is the pre-existing behaviour for an unlimited reviewer timeout, and the reviewer accepted it when the docs stopped advertising 0s as a normal gate limit. Flag it only if a change makes unlimited gates more common, or claims the lease covers them.

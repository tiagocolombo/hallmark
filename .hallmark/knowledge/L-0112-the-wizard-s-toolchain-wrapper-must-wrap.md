---
id: L-0112
kind: rule
scope: ["src/commands/wizard.rs"]
lens: correctness
source: ["H-0038/F14", "H-0070/F2"]
status: accepted
used: 0
---
# The wizard's toolchain wrapper must wrap every command of a compound gate, and must leave a table-form gate ({cmd, timeout}) exactly as written instead of stringifying it.

A gate such as `cd web && npm test` is run by `sh -c`, so a prefix like `nix develop --command` placed before the whole string wraps only the first segment; split on shell operators and wrap each segment, or refuse and say so. The table form of a gate carries its own timeout, so the wrapper must not treat it as a string: wrapping it turns the table into a broken command such as the JSON text as a program name, and the limit is lost. To check, a wizard test should run in a wrapper-detected repo with a table gate and a compound gate, and assert the table gate is unchanged and every segment carries the prefix.

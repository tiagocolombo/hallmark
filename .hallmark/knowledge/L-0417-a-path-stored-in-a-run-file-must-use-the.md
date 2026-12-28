---
id: L-0417
kind: rule
scope: ["src/instances.rs", "src/commands/trace.rs", "src/web/mod.rs"]
lens: correctness
source: ["H-0113/F1"]
status: accepted
used: 0
---
# A path stored in a run file must use the same display form as the reply that reports it, or a Windows test sees two spellings.

The run file and the reply from a command such as hall web -d or hall web -l must both take the path through the same display function, since a raw native path and a forward-slash path differ on Windows. The mismatch passes on Linux and macOS and fails only on Windows CI. Check the stored value against the reply in any test that reads both.

---
id: L-0113
kind: rule
scope: ["src/commands/wizard.rs", "src/settings.rs"]
lens: correctness
source: ["H-0038/F15"]
status: accepted
used: 0
---
# A wizard answer that resets a list to its default must record the default, not let a later question fall back to the current value.

The plan's reader for a key checks whether a change exists and, when its value is None, falls back to the value currently in the file. So typing '-' to reset gates was undone when a later question (the toolchain shell wrapper) re-read gates and found the old value. When a reset is recorded, the reader must treat an explicit default as a change and must not look up the current file value. Test by resetting a key with an existing value and then answering a later question that touches the same key.

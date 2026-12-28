---
id: L-0298
kind: rule
scope: ["src/web/mod.rs", "src/tui/mod.rs"]
lens: correctness
source: ["H-0087/F10"]
status: accepted
used: 0
---
# On Windows, pass explorer a native backslash path; paths::display turns backslashes into forward slashes, which explorer reads as a switch and opens the wrong folder.

Opening the redirect page on Windows must use the native path string, not the display form. The OS opener cannot be driven by a deterministic test, so review it by reading the call site and check any new opener call against this.

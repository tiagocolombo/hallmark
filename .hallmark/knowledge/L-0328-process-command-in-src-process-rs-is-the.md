---
id: L-0328
kind: map
scope: ["src/process.rs", "tests/sources.rs", "src/**"]
source: ["H-0093"]
status: accepted
used: 0
---
# process::command in src/process.rs is the only constructor for child Commands, and tests/sources.rs fails on any new Command::new call site.

Every git, gh, claude, cargo and gate child is built through process::command, which on Windows sets CREATE_NO_WINDOW when hall has no console (the detached daemon case). The flag choice lives in a pure creation_flags(has_console) function that every OS compiles. A new spawn that calls Command::new directly bypasses that fix and reopens the per-child console window of issue #119, so a review should check that the new code uses the helper.

---
id: L-0329
kind: rule
scope: ["src/process.rs"]
lens: evidence
source: ["H-0093/F1"]
status: accepted
used: 0
---
# A platform-specific spawn flag must be decided in a pure function compiled on every OS, with a unit test that pins both arms.

A flag set only under cfg(windows) is never run by the Linux or macOS test suites, and Windows CI still passes if the condition is flipped or the constant is mistyped. Put the decision and the value in a function such as creation_flags(has_console) and test both branches on every platform. Reject a fix whose only evidence is a Windows-only test that merely runs a command.

---
id: L-0330
kind: rule
scope: ["src/daemon/service.rs"]
lens: repo_rules
source: ["H-0093/F2"]
status: accepted
used: 0
---
# Code under cfg(windows) is never compiled by the Linux clippy job, so an unused import left there after a call site changes reaches main unnoticed.

When a change moves a call out of a #[cfg(windows)] module, check that module's imports for names nothing uses any more, such as std::process::Command after the call moved to process::command. The ubuntu-only clippy gate does not compile the module, so only a reviewer reading the file catches it. The lint must be run on a Windows target for the change to be proven clean.

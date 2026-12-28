---
id: L-0402
kind: rule
scope: ["src/runner.rs"]
lens: security_tenancy
source: ["H-0112/F5", "H-0112/F6"]
status: accepted
used: 0
---
# Write-deny rules for a granted read directory must use Claude Code's absolute double-slash form, and tests must pin the exact rule text.

A rule written with a single leading slash or a bare path is read by Claude Code as relative to the project, so acceptEdits could still write into the granted folder. Tests should assert the exact Edit and Write entries, not just that some Edit rule exists. Windows drive paths are not yet given the absolute form (H-0112 F6 is still open), so check them separately when touching this function.

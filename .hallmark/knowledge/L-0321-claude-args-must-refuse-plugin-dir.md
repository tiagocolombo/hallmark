---
id: L-0321
kind: rule
scope: ["src/config.rs", "docs/configuration.md"]
lens: security_tenancy
source: ["H-0092/F5"]
status: accepted
used: 0
---
# claude_args must refuse --plugin-dir alongside --mcp-config, because plugin hooks and servers would run outside the sandbox on every headless run.

Plugin hooks run as the person on every headless run, and the sandbox does not cover them. Config parsing accepts unknown flags, so the refusal list is the only guard here. The configuration doc and ADR 0053 must name the refused flags the same way the code does.

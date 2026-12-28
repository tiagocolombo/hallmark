---
id: L-0326
kind: false-positive
scope: ["src/runner.rs", "src/config.rs"]
lens: correctness
source: ["H-0092/F8"]
status: accepted
used: 0
---
# Do not flag that headless runs do not pass --tools; the web tools are removed with --disallowedTools by design, as ADR 0053 records.

The sandbox change restricts web access by denying WebFetch and WebSearch through --disallowedTools, not by passing an allowlist with --tools, so every other built-in tool stays in context. The reason is recorded in ADR 0053. A reviewer who sees no --tools flag in the runner should check that ADR before raising it as a gap in the request.

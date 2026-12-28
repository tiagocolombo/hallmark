---
id: L-0151
kind: rule
scope: ["src/runner.rs"]
lens: operability
source: ["H-0054/F2"]
status: accepted
used: 0
---
# When a headless run ends without a result line, its failure reason must come from stderr or non-event output, never from the head of the raw stream, because the init line is not an error message.

A run that crashes after printing its init and assistant lines leaves no result, and classify previously took the first 200 bytes of raw stdout as the unreadable-output reason, which then reached run_failed, the hold reason and hall status. The fallback order should be stderr, then output that is not stream events, then a plain no-output message. Check any new failure path in runner::classify for this.

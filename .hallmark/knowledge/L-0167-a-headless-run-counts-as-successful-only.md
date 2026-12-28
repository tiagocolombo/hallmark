---
id: L-0167
kind: rule
scope: ["src/usage.rs"]
lens: correctness
source: ["H-0054/F12"]
status: accepted
used: 0
---
# A headless run counts as successful only when its stream holds a `result` line, so PrintResult::parse must never take an unknown event type such as a tool_progress heartbeat as the result.

A run killed mid-tool-call (OOM, kill, crash) emits heartbeat-style events but no result line, and a parser that falls through to any line carrying session_id reads it as a finished result. Check that the parse in src/usage.rs matches only the result type before it reports success or a cost. Tell it apart by a test where the stream ends after a non-result event and the run must not read as ok. This finding was still open when H-0054 was approved, so verify it against the current code.

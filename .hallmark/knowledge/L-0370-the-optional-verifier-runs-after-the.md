---
id: L-0370
kind: map
scope: ["src/assayer/verify.rs", "src/assayer/review.rs", "plugin/agents/verifier.md"]
source: ["H-0102"]
status: accepted
used: 0
---
# The optional verifier runs after the reviewer and the security pass, and before the person's words are marked delivered and the verdict recorded.

The verifier is off unless verify is set, and it only tries to refute blocking findings that are not pre-existing. Because it runs after the security pass, it also checks blocking findings that pass adds. It runs before the words are marked delivered, so a round discarded during checking is reviewed again with the person's notes.

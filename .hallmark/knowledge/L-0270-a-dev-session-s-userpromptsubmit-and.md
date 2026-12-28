---
id: L-0270
kind: rule
scope: ["src/hooks.rs"]
lens: evidence
source: ["H-0062/F15"]
status: accepted
used: 0
---
# A dev session's UserPromptSubmit and SessionStart hooks must leave a person's words to the loop while the item is in checks, review or fixing, and a test must pin that with an item in fixing.

The session hook must give a pull-back or retry reason to the session only when the item is out of the loop; in checks, review or fixing the fixer or reviewer gets it instead. Without the state check, a session run of hall retry during fixing can take words that the next fixer prompt needed. Pin this with a test that sets the item to fixing and asserts that the hook prints no words section and records no reasons_delivered event, not only a test that a pull-back reaches the session.

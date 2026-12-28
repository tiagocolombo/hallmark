---
id: L-0172
kind: rule
scope: ["src/words.rs", "src/assayer/prompt.rs"]
lens: security_tenancy
source: ["H-0062/F2", "H-0062/F7", "H-0062/F12"]
status: accepted
used: 0
---
# Only notes written by the person (actor you) may appear under the 'What the person said' heading, both in words.rs and in the reviewer prompt's rendering.

Notes an agent or the Delivery office writes, such as propose-ready's filled-in note, a Delivery office ready note, or the shipper's rebase note, must be labelled as the author's or office's note and never placed under the person's heading. The filter in words.rs is not enough on its own, because prompt.rs prints the latest Ready note separately and can put an author note under the person's heading as well. A test should show a dev-session ready note followed by a retry reason, and assert the author note is not labelled as the person's words.

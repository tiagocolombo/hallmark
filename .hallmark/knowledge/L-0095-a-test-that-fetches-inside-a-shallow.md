---
id: L-0095
kind: rule
scope: ["tests/update.rs"]
lens: correctness
source: ["H-0037"]
status: accepted
used: 0
---
# A test that fetches inside a shallow clone must pass --update-shallow, because CI checkouts are shallow and a plain fetch fails there.

The update test failed only on CI's shallow checkouts, not on developer clones, so it passed locally and broke in the pipeline. Adding --update-shallow to the fetch in tests/update.rs fixed it. When a test runs git fetch against a repository that CI may have cloned with a depth limit, include that flag, and check the test on a shallow clone rather than only a full one.

---
id: L-0099
kind: map
scope: ["src/delivery.rs", "src/worker.rs"]
lens: first_principles
source: ["H-0040"]
status: accepted
used: 0
---
# The PR watch runs in its own delivery-watch worker, separate from the delivery worker: each watched base is checked with git ls-remote at most every 10 seconds, a moved base makes every PR on it due at once, and each tick reads all due PRs in one pass.

Before this change the Delivery office watched PRs inside the delivery worker, so a merged or closed PR could take up to two minutes to notice. The watch now has its own worker, so a long rebase dev run in the delivery worker does not block it. Mergeability reported as UNKNOWN is re-read on a short interval, and a PR is recorded delivered only once. Use this to tell which worker a watch change touches and why a base check is cheap.

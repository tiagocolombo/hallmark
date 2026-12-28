---
id: L-0430
kind: rule
scope: ["docs/spikes.md"]
lens: evidence
source: ["H-0118/F7"]
status: accepted
used: 0
---
# A spike row may claim a probe ran only when that probe actually ran; otherwise it must say inferred.

A headless run inside a sandbox may be unable to reach the API it needs, so its output proves nothing about the toolchains it claims to probe. Rows for runs that did not happen must be labelled inferred or unverified, and the spike must list which probes are still missing. Check the run log before accepting a probe result.

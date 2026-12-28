---
id: L-0252
kind: rule
scope: ["src/assayer/cache.rs", "src/assayer/checks.rs"]
lens: correctness
source: ["H-0071/F10"]
status: accepted
used: 0
---
# A cache hit must come from the key's latest run: a pass followed by a later failure on the same key is not served, even if an older pass exists.

passed() in the checks cache must read the most recent run recorded for a key and serve it only when that run exit-0s; searching backwards for any earlier pass lets a flaky gate that failed on a later round be treated as green. The test to pin this is a red, green, red sequence on one key that must produce no hit, and it fails under a reverse find for the first pass. Check this whenever the hit rule in cache.rs changes.

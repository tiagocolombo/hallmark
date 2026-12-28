---
id: L-0188
kind: map
scope: ["src/assayer/cache.rs", "src/assayer/checks.rs"]
lens: correctness
source: ["H-0071"]
status: accepted
used: 0
---
# The checks cache keeps one append-only jsonl file per key, with a line per run, and the latest run for a key decides whether it is served.

Despite the request's wording of <key>.json, src/assayer/cache.rs writes checks-cache/<key>.jsonl and appends a line for every CheckRun. A hit is served only when the latest recorded run for that key exited 0, so an older pass never hides a newer failure on the same tree. A reader that wants a key's full history, such as a later flaky-gate detector, should read every line of that file, not just the first.

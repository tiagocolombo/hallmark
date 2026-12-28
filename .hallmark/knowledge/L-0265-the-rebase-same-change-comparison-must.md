---
id: L-0265
kind: rule
scope: ["src/assayer/rebased.rs", "src/git.rs"]
lens: correctness
source: ["H-0082/F15"]
status: accepted
used: 0
---
# The rebase same-change comparison must compare the patch bytes, not text decoded lossily and re-split by lines, because two differing non-UTF-8 bytes, CRLF endings or trailing spaces can compare equal.

git::run decodes diff output with lossy UTF-8 and trims its end, and by_file splits with str::lines(), which drops a carriage return before a newline. Two rewrites that differ only in one Latin-1 byte, a CRLF, or trailing whitespace then look identical and the approval is carried with no review. When changing the comparison, feed it the raw bytes, or check that a test with a Latin-1 byte and a CRLF-only change is reviewed rather than carried.

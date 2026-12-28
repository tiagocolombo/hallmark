---
id: L-0394
kind: rule
scope: ["src/library/records.rs"]
lens: correctness
source: ["H-0106/F2"]
status: accepted
used: 0
---
# A records commit must stage only the planned paths, because git add fails the whole command when one pathspec directory is missing.

The records commit adds files under the knowledge directory and the gazette directory. On a base with no knowledge directory yet, a pathspec naming that directory makes git add exit with an error, so a plan holding only pages commits nothing. Pass only the file paths the plan wrote, plus tracked deletions, to git add. A test should cover a page-only plan on a base without the knowledge directory.

---
id: L-0451
kind: map
scope: ["src/git.rs", "src/web/**", "src/tui/app.rs", "src/library/librarian.rs"]
lens: correctness
source: ["H-0125", "H-0139/F1"]
status: accepted
used: 0
---
# An item's diff range is chosen in src/git.rs from its fork point, falling back to the local base when no origin/<base> exists, and the web, terminal app and librarian all read that one range.

diff_base finds the fork point against refs/remotes/origin/<base> when it exists, and against refs/heads/<base> through the shared landed_on helper when a project has no remote. A locally fast-forwarded item lands outside origin, so any reader that skips the local fallback shows an empty diff. Check that a change to the diff range keeps a no-origin project working.

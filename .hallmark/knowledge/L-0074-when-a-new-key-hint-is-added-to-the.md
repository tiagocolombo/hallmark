---
id: L-0074
kind: rule
scope: ["src/tui/ui.rs", "tests/snapshots/tui__*.snap"]
lens: operability
source: ["H-0029/F1"]
status: accepted
used: 0
---
# When a new key hint is added to the office or board key bar, check that the existing hints (w worktree, o PR, esc board) still fit the 120-column snapshot width.

The key bar in the terminal app's office is a single line that truncates at the right edge, so adding hints such as x drop and X drop all can push the return-to-board and open-worktree or open-PR hints off screen. The tui__inbox_fill, tui__inbox_question and tui__inbox_ready snapshots show this as missing text. A change that adds or lengthens a key hint should be checked against those snapshots, and the reviewer should confirm the navigation hints are still visible. Finding H-0029/F1 was still open when the item closed, so treat this as a risk to verify rather than a settled fix.

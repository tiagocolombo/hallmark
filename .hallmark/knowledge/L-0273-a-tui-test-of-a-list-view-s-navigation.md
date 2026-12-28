---
id: L-0273
kind: rule
scope: ["tests/tui.rs"]
lens: evidence
source: ["H-0084/F2"]
status: accepted
used: 0
---
# A TUI test of a list view's navigation must press both directions and assert the column or help row the view adds for multi-base cases, because a test that presses only one direction lets the other arm be deleted unnoticed.

Tests that press only the up key and use a single-base plan pass with the down arm, the multi-base column, or the help-row insertion removed. When a new key or column is added to a TUI view, add a test that presses the key past the first row and asserts the rendered result with a multi-base plan. The help row after leaving the view also needs its own assertion.

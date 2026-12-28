---
id: L-0228
kind: rule
scope: ["src/budget.rs", "src/library/librarian.rs"]
lens: correctness
source: ["H-0068/F5"]
status: accepted
used: 0
---
# The per-item budget cap must not apply to librarian (distill) runs, so a closed item over its cap is still distilled instead of getting a silent hold.

budget::check_with skips the per_item cap when the role is the librarian, and run_metered therefore never returns an item-level stop or records a budget hold for a distil run. Any change to the item cap, or a new default cap, must keep that exemption, and a unit test must fail if it is removed. The budget::check doc comment lists which runs skip the item cap, and it went stale once the librarian was exempted (H-0068/F9), so update it in the same change.

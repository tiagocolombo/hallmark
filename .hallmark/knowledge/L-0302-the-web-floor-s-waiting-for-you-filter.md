---
id: L-0302
kind: rule
scope: ["src/web/assets/**", "src/commands/hud.rs"]
lens: correctness
source: ["H-0087/F15", "H-0087/F16"]
status: accepted
used: 0
---
# The web floor's 'waiting for you' filter and item-card findings must come from complete item data, not from hud's trimmed lists.

hall hud fills needs_you with only the first three inbox entries and its loop block covers only checks, review, fixing and hallmarked items, so an item held for budget or an escalated item can show as running with no open findings. A floor filter or card that reads these fields will hide the items the person must decide on while the KPI counts them. When reviewing a change to the floor, check that the filter and the card band consult the held state and the item's findings, and that the KPI and the filter count the same set.

---
id: L-0478
kind: rule
scope: ["src/web/assets/app.js"]
lens: correctness
source: ["H-0132/F1"]
status: accepted
used: 0
---
# A web item page must show each dependency's own state from the full status list, never infer it from this item's state.

The Story tab's waits-for links in the web app must take each dependency's state and outcome from the full status list, not from the state of the item being viewed. Inferring it from this item's state leaves a blank state once the item has started and reads a dropped dependency as finished. Check that the dependency's own state is rendered whatever state the viewing item is in, and that a failed list read falls back to a plain link.

---
id: L-0275
kind: map
scope: ["src/library/briefing.rs", "src/assayer/prompt.rs"]
lens: first_principles
source: ["H-0075"]
status: accepted
used: 0
---
# The Library briefing's token cap is chosen per review by effort: low 2k, medium 4k, default and max briefing_limit, never above briefing_limit, with scoped learnings filled before search hits.

library::briefing (src/library/briefing.rs) takes the review's effort and computes its cap through cap_for, and prompt.rs passes the effort into it at the review prompt build. Scoped learnings (path-glob matches) are admitted first, and search hits fill whatever budget remains, so a low-effort review may get only the scoped entries. The cap is measured in chars/4 tokens. A change to the effort tiers or the ordering must update the docs for briefing_limit and this map together.

---
id: L-0134
kind: rule
scope: ["src/assayer/prompt.rs", "src/extensions.rs", "extensions/**", ".hallmark/review.md"]
lens: repo_rules
source: ["H-0052/F3"]
status: accepted
used: 0
---
# Text that enters the reviewer prompt from an extension or the repo's review note must count as sensitive, so a small edit to it still gets full review effort.

The reviewer prompt now includes the reviewer note and headless rule from src/extensions.rs and the code-review text from extensions/**, in the same way it includes plugin/**. The sensitive-path list in .hallmark/review.md has to cover these paths, or a short item that rewrites that prompt text gets low effort and no full-review trigger. Check the sensitive list whenever a new source of reviewer prompt text is added.

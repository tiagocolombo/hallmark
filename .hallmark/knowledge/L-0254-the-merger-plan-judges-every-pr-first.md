---
id: L-0254
kind: map
scope: ["src/merger.rs", "src/commands/queue.rs"]
lens: correctness
source: ["H-0083"]
status: accepted
used: 0
---
# The merger plan judges every PR first, then walks each base in dependency-first order, with each PR claiming the files it touches so later PRs on those files wait.

plan in src/merger.rs gives each PR a verdict, then orders PRs so a PR comes after the PRs in its line that it waits for, otherwise oldest first. Shipped PRs with CI pending or behind the base claim their files; held, CI-red, lit-only and not-ours PRs claim nothing; a reopened PR's claim applies only to newer PRs. A busy base demotes Merge verdicts but not Rebase verdicts. hall queue reports the same plan without merging, so changes to claims change both.

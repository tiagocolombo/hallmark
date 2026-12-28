---
id: L-0111
kind: rule
scope: ["docs/index.html", "docs/**", "README.md"]
lens: correctness
source: ["H-0042/F1"]
status: accepted
used: 0
---
# A docs page that shows hall commands or flags must name only subcommands and flags that exist in src/cli.rs on main, not in the PR's own branch.

Landing and reference pages can be published (for example by GitHub Pages from docs/) before the code they describe merges, so a command that exists only in an unmerged PR fails for visitors with a clap usage error. Check each `hall <subcommand>` and flag shown in the page against the Cmd enum and Args structs on main. The page was fixed by replacing `hall config set` and `hall setup --interactive` with `hall budget --set daily=4M`, which main's BudgetArgs.set accepts.

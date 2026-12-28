---
id: L-0284
kind: map
scope: ["src/merger.rs"]
lens: first_principles
source: ["H-0085"]
status: accepted
used: 0
---
# The merger's base-tip guard reads each base tip's check runs into green, running or red, holds merges and rebases onto a red base, and records red bases in merger.json for the base_red inbox entry.

Each merger pass re-reads the base tip, not only when a PR is ready, so base_red can leave when main goes green even with every PR waiting on CI. A red tip stops merges and rebases onto that base, and the running or new-tip states wait instead of merging. Recorded red bases and pending tips are kept in merger.json so a pass that cannot read GitHub keeps the same stop. The by-hand merge hint is built from the configured merge command.

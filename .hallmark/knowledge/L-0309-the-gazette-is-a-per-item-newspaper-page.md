---
id: L-0309
kind: map
scope: ["src/gazette/**", "src/commands/gazette.rs", "src/library/librarian.rs"]
source: ["H-0091"]
status: accepted
used: 0
---
# The Gazette is a per-item newspaper page: code fills the facts from the journal and the librarian's Haiku run writes only prose, with the page reprinted from code later.

src/gazette/ holds the page builder (mod.rs for printing, refresh and attachments; page.rs for the facts; html.rs for the markup and inline SVG; gazette.css for the embedded styles). The librarian prints a page in the same tick it distils a closed, escalated or dropped-after-escalation item, and later merge or CI events reprint it from code with no model run. A page is printable only in those states, so a reopened item keeps its old page and must not fail a reprint.

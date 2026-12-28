---
id: L-0067
kind: rule
scope: ["src/config.rs", ".hallmark.toml"]
lens: security_tenancy
source: ["H-0028/F2"]
status: accepted
used: 0
---
# Free-path matching must strip a #anchor before comparing, and default free paths must not cover the review rules file, CLAUDE.md or plugin prompts.

A free path lets an edit or commit skip the item gate, so a broad default such as Markdown anywhere lets the reviewer's rules or the plugin prompts change on main without an item. The anchor-stripping must match how base::rules reads entries, or a protected section is left unguarded. In this repo, free is limited to docs/ so plugin prompts that are compiled into the binary stay gated.

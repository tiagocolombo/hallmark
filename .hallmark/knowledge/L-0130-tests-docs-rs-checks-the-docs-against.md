---
id: L-0130
kind: map
scope: ["tests/docs.rs", "docs/configuration.md"]
lens: evidence
source: ["H-0049"]
status: accepted
used: 0
---
# tests/docs.rs checks the docs against the CLI and config surface: it compares hall help --json and hall config list with the prose in the docs.

The docs drift test reads the subcommands and flags from `hall help --json` and the config keys from `hall config list`, then checks that docs/configuration.md mentions each one. The settings check matches on a key's last dotted segment, so it is a word-level check, not a check on the full key path. Review a change to docs or config keys by running this test against the new key list, not by reading the prose.

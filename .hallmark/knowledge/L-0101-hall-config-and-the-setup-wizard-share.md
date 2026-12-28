---
id: L-0101
kind: map
scope: ["src/commands/config.rs", "src/commands/wizard.rs", "src/settings.rs"]
lens: first_principles
source: ["H-0038"]
status: accepted
used: 0
---
# hall config and the setup wizard share one write path: settings resolves each key to a scope and file, and the wizard records its plan through the same edit code.

`hall config get|set|unset|list` reads and writes .hallmark.toml or the user config.toml, using toml_edit so comments survive. Keys are checked against the Config and UserConfig schemas, and settings::parse validates values. The `route()` step in config.rs decides which file a key goes to, and the wizard in wizard.rs builds a plan of changes and applies it through the same settings edit code, so `hall setup --interactive` and `hall config set` cannot diverge. A change to key routing or validation has to be checked in both entry points.

---
id: L-0239
kind: false-positive
scope: ["src/config.rs"]
lens: correctness
source: ["H-0069"]
status: accepted
used: 0
---
# Do not flag a removed config key as a break for old .hallmark.toml files that still set it: Config has no deny_unknown_fields, so unknown keys load and are ignored.

Removing a field from Config (such as the never-read reviewer key) does not make existing .hallmark.toml files fail to load, because Config does not reject unknown keys. Reviewers in H-0069 accepted this in both rounds. Check that the parse still tolerates unknown keys before raising a compatibility finding; only the docs need to say the key is ignored.

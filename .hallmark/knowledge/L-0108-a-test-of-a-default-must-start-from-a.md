---
id: L-0108
kind: rule
scope: ["tests/config.rs", "tests/common/mod.rs"]
lens: evidence
source: ["H-0038/F4", "H-0038/F10", "H-0068"]
status: accepted
used: 0
---
# A test of a default must start from a repo with no matching config table, and must remove the matching HALL_* variable, because this repo's own .hallmark.toml sets [budget] per_item and daily explicitly.

Tests of a [tools] or repo-notify setting must remove the matching HALL_* variable or start from a non-null default, because environment overrides hide the default under test. The same holds for budget defaults: the repo's own .hallmark.toml sets per_item and daily, so a test of the new default must run in a fresh repo with no [budget] table. Setting those keys explicitly in this repo is intentional and is not a reason to change the defaults.

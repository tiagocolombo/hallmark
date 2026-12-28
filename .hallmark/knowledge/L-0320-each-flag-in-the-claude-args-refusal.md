---
id: L-0320
kind: rule
scope: ["src/config.rs", "tests/config.rs"]
lens: evidence
source: ["H-0092/F4"]
status: accepted
used: 0
---
# Each flag in the claude_args refusal list must be pinned by a test in both its bare and =value forms, because a deleted entry otherwise passes unnoticed.

The loosening-flag list in config.rs refuses permission-bypass and tool-widening flags such as --allowedTools, --tools, --setting-sources, --permission-prompt-tool and --allow-dangerously-skip-permissions. A test that only checks the kebab-case alias of one flag leaves the others unguarded. Deleting any single entry from the list should fail a test.

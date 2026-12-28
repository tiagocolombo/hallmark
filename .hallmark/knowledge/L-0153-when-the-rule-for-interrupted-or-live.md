---
id: L-0153
kind: rule
scope: ["docs/commands.md", "src/trace.rs"]
lens: repo_rules
source: ["H-0054/F5"]
status: accepted
used: 0
---
# When the rule for interrupted or live trace runs changes, update the hall trace reference in docs/commands.md in the same change, since it states the rule in prose.

The reference still said a stream with no end line is interrupted when a newer run exists or no live lease began before it, after the liveness rule moved to the per-run lock. Docs that restate a trace rule drift the moment the code changes, so the same commit must edit the reference text.

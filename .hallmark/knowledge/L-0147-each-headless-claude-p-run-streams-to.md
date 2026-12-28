---
id: L-0147
kind: map
scope: ["src/trace.rs", "src/runner.rs", "src/commands/trace.rs"]
source: ["H-0054"]
status: accepted
used: 0
---
# Each headless claude -p run streams to runs/<stamp>-<role>.jsonl and is read as live or finished through a per-run lock file, and trace readers and the now block derive their state from that.

The runner writes each run's stream-json into the item's runs/ directory and ends it with a hall_run_end line, while holding an fs4 lock on a sibling <stamp>-<role>.lock for as long as the run lives. src/trace.rs derives a run's state from the end line plus the lock, and src/commands/trace.rs (hall trace, --follow, --open, --list) and the now block render from that derivation. Liveness is therefore a property of the run's own lock, not of the item lease.

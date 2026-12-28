---
id: L-0015
kind: rule
scope: ["src/commands/daemon.rs", "src/cli.rs", "src/worker.rs", "src/daemon/pause.rs", "src/lease.rs", "src/commands/flow.rs"]
lens: repo_rules
source: ["H-0011/F3", "H-0142/F11", "H-0142/F15"]
status: accepted
used: 0
---
# When adding a daemon subcommand or worker, update the schema text, README and DESIGN lists, the worker list, MODEL_WORKERS, the --only help, the Lease role comment, and the words-recipient lists in the same change.

A new worker such as the Builder appears in several places: src/worker.rs, MODEL_WORKERS in src/daemon/pause.rs, the hall daemon run --only help, the Lease.role comment, the setup skill, and the command docs that say who receives the person's words. Each left out is a silent gap that a reviewer will find by reading. Check every one named above in the same change.

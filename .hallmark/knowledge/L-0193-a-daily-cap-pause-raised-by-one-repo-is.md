---
id: L-0193
kind: rule
scope: ["src/daemon/run.rs", "src/config.rs", "src/budget.rs"]
lens: correctness
source: ["H-0068/F2"]
status: accepted
used: 0
---
# A daily-cap pause raised by one repo is shared by every repo the daemon serves, including repos whose budget is set to none.

When one repo hits its daily budget, the daemon's pause stops the model workers for all served repos until the reset, because the pause is recorded across repos. Any change that adds or changes a default daily cap therefore widens who is paused, so review it against repos that opted out with none. Docs must state the shared pause, as docs/configuration.md now does.

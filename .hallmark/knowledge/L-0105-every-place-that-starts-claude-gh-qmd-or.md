---
id: L-0105
kind: rule
scope: ["src/**"]
lens: correctness
source: ["H-0038/F5", "H-0038/F7"]
status: accepted
used: 0
---
# Every place that starts claude, gh, qmd or cargo must resolve the program through the Tool enum's command(), so a [tools] path works in new --open, flow, and the TUI hand-over, not only in the runner, doctor and setup.

Setting tools.claude to a path outside PATH is a documented workaround. A bare Command::new("claude") anywhere in the code, including new.rs --open, the development branch of flow.rs, and hand_over in tui/app.rs for `claude --resume`, ignores that setting and fails with 'could not start claude'. When reviewing a change that spawns one of these tools, check that it calls the Tool command resolver.

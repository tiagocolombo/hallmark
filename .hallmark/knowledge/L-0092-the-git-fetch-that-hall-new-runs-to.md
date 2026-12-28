---
id: L-0092
kind: rule
scope: ["src/commands/new.rs", "src/commands/flow.rs", "src/delivery.rs", "src/tui/app.rs", "src/merger.rs"]
lens: operability
source: ["H-0030/F9", "H-0064/F4", "H-0080/F4"]
status: accepted
used: 0
---
# The git fetch that hall new runs to start a branch from origin/<base> must run before the repo lock is taken, with terminal prompts off and a kill timeout, because a hung fetch under the lock blocks every daemon claim and every hall ask.

Git has no default timeout, so on a stalled network a fetch inside with_repo_lock can hold .lock for minutes and block daemon workers, hall ask and other hall new calls. The fetch should run first with GIT_TERMINAL_PROMPT=0, stdin closed and a bounded wait, falling back to the local base if it fails. The same applies to any base fetch in the ready path (flow.rs via delivery::base_ref_capped), which the terminal app calls on its UI thread, so a fetch there must use the capped helper and never prompt. The merger's hall queue is a reader in the same way: it must resolve bases with the capped helper, and only the daemon tick may use the unbounded one. Check that any new network call sits outside the repo lock. This is a sibling of the lock-scope rules for the daemon and the stamp ref.

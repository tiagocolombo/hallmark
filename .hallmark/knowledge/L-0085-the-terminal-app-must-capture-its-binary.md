---
id: L-0085
kind: rule
scope: ["src/tui/mod.rs"]
lens: correctness
source: ["H-0034/F3"]
status: accepted
used: 0
---
# The terminal app must capture its binary path once at startup and stat that stored path on each tick, because on Linux current_exe() reads /proc/self/exe, which shows '(deleted)' after hall update renames the new binary over the old.

hall update swaps the binary by rename (swap_in), so a per-tick current_exe() check silently never sees a change on Linux and the app runs the old build indefinitely. The restart should re-execute the path stored at startup, carried in the updated exit value. To tell whether it holds, look for any current_exe() call inside the event loop and confirm the test or manual check covers a renamed binary on Linux.

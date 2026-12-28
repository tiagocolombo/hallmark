---
id: L-0214
kind: rule
scope: ["src/runner.rs"]
lens: evidence
source: ["H-0077/F2", "H-0082/F16"]
status: accepted
used: 0
---
# In runner wait loops, call wait_timeout with the time left plus 1ms, and test that the +1ms is pinned, because a timing test that only checks the total wait passes with the raw remainder.

On Unix, wait-timeout subtracts the time it has already used before polling, so a remainder just under 1ms becomes a zero-length poll that returns Ok(None) immediately; a loop that calls it repeatedly then busy-spins until the deadline. Passing left plus 1ms makes one call reach the deadline. A test of the early-wake path must fail when the +1ms is removed, for example by making the second wait land on a sub-millisecond remainder, since asserting only that each ask is about 200ms passes either way. Flag any new wait loop that passes the raw remaining duration.

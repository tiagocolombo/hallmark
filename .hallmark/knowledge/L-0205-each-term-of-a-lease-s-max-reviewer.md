---
id: L-0205
kind: rule
scope: ["src/assayer/mod.rs", "src/shipper.rs"]
lens: evidence
source: ["H-0070/F1"]
status: accepted
used: 0
---
# Each term of a lease's max (reviewer timeout, longest gate, rebase limit) needs a test that fails when that term is dropped, because a unit test of longest_gate_secs alone does not pin the lease.

lease_ttl_for, rebase_lease_ttl and the shipper's renewal each take a max over several limits, and removing one term leaves every test green unless a test drives the lease with a gate longer than the reviewer timeout. For each term, add a test that sets the other terms lower and asserts the lease value, so the test fails when that term is removed. Check this when a limit is added to a lease.

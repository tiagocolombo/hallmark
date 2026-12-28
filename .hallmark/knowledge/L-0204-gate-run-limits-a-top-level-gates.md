---
id: L-0204
kind: map
scope: ["src/assayer/checks.rs", "src/config.rs"]
lens: correctness
source: ["H-0070"]
status: accepted
used: 0
---
# Gate run limits: a top-level gates_timeout (default 20m) bounds each gate, a gates entry may be a string or a { cmd, timeout } table, and the reviewer's [budget.review] timeout no longer applies to gates.

gate_timeout_secs in config.rs resolves the limit for each gate, and the assay checks and the rebase checks both run through gates_at in src/assayer/checks.rs, so both read the same limit. The assayer's lease_ttl_for and the shipper's renewal take the longest gate via longest_gate_secs, so a lease must outlast the slowest gate, not only the reviewer. A gate with timeout 0s is unlimited and is counted as 0 by longest_gate_secs.

---
id: L-0141
kind: rule
scope: ["src/shipper.rs", "tests/shipper.rs", "tests/delivery.rs"]
lens: evidence
source: ["H-0053/F2"]
status: accepted
used: 0
---
# Tests of the update comment must pin each of its parts: the findings-since-last-ship filter (shipped_round), each reason arm (CI fix, rebase), and the listing of what changed.

A mutation that sets shipped_round to 0, or that deletes the CiFixRequested or RebaseRequested reason arm, can leave the suite green when the only update tests just check that a comment exists. Each mutation needs a test that fails. The test should include a finding settled before the last ship and confirm it is left out.

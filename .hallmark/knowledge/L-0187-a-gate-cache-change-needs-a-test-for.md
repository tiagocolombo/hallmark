---
id: L-0187
kind: rule
scope: ["src/assayer/checks.rs", "src/shipper.rs", "tests/assayer.rs", "tests/delivery.rs"]
lens: evidence
source: ["H-0071/F2", "H-0071/F5", "H-0071/F7", "H-0071/F8"]
status: accepted
used: 0
---
# A gate-cache change needs a test for each of its branches: a cache write that fails must not fail the check, a fully cached run must skip the assay checkout, the cached marker must reach the PR comment and export, the forced-prefix choice must be pinned with a three-gate order, and the shipper's post-rebase gates_at cache path and a change to the gates list must each have a test.

The cache adds behaviours that mutation testing can remove without any test failing on Unix: the error arm around cache::record in checks.rs, the skipped checkout of the assay slot when every gate is a hit, and the cached flag shown in the PR comment and hall export. Pin each one, for example by putting a plain file where checks-cache should be so create_dir_all fails and asserting the checks still pass. The rerun-up-to-the-last-miss rule needs a gate order of miss, hit, miss, because with a two-gate or one-miss order, changing rposition to position passes every test. The shipper's gates_at serves from the same cache, so it needs its own test that puts a pass for the approved tree in the cache and asserts the gate ran zero times after a rebase onto the same tree; delivery tests that only append checks events never reach that path. Changing the gates list must also be tested to rerun a previously passed gate, since a key that ignored gates would pass silently.

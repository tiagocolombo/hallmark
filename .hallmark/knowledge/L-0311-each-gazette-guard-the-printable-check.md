---
id: L-0311
kind: rule
scope: ["tests/gazette.rs", "src/gazette/**", "src/commands/gazette.rs"]
lens: evidence
source: ["H-0091/F2", "H-0091/F8"]
status: accepted
used: 0
---
# Each Gazette guard (the printable check in hall gazette and refresh, the 5 MB attachment cap, request-link listing) needs a test that fails when that guard is deleted.

Gazette tests have passed while the printable guard in the command, the printable guard in refresh, the size cap and the request links were removed, because no test sends a reopened item that already has a page or a file over the cap. Before approving a Gazette change, check that a test for each such guard fails under its deletion. A test that only checks the exit code and that the page is unchanged does not pin the refresh guard.

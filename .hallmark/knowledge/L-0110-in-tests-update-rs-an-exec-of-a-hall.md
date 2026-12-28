---
id: L-0110
kind: rule
scope: ["tests/update.rs"]
lens: correctness
source: ["H-0041"]
status: accepted
used: 0
---
# In tests/update.rs, an exec of a hall binary just written to disk must retry when it fails with ExecutableFileBusy (ETXTBSY), because Linux can refuse the exec while the write handle is still open.

The update tests copy a hall binary and then run it straight away, and on Linux that exec can fail intermittently with Text file busy. The fix in H-0041 retries the run on ExecutableFileBusy with a short wait and a bounded number of attempts, and leaves other errors unretried. A new test that execs a freshly written binary without this helper should be flagged, since it will flake on CI in the same way.

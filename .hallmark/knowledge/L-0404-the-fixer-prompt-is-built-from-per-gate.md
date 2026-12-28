---
id: L-0404
kind: map
scope: ["src/fixer.rs", "src/findings.rs"]
source: ["H-0112"]
status: accepted
used: 0
---
# The fixer prompt is built from per-gate log sections, findings split by review state, and the previous attempt's failure.

gate_section in fixer.rs extracts each failing gate's own section from the combined checks log, with gate_tail as a fallback. findings.rs keeps claimed-fixed findings apart from those a review kept open, using claimed_reviewed. last_fixer_failure supplies the previous attempt's reason on a retry, and settle() adds gate names and the fixer's summary to run_failed and held reasons.

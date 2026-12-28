---
id: L-0209
kind: rule
scope: ["src/gate.rs", "tests/hooks.rs"]
lens: evidence
source: ["H-0066/F2"]
status: accepted
used: 0
---
# Each gate.rs parser arm needs a test that fails when that arm is deleted, such as the heredoc walk, bisect run, filter-branch, direnv exec and env -C.

Gate parser arms are easy to remove without any test noticing, because the surrounding shapes are still flagged by other paths. A reviewer should delete the arm in the diff and confirm a named test in tests/hooks.rs goes red. Arms that carry only a suspect or only an op need separate tests, since each one can drop silently.

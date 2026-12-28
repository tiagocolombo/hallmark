---
id: L-0217
kind: rule
scope: ["src/gh.rs"]
lens: correctness
source: ["H-0078/F1"]
status: accepted
used: 0
---
# A GitHub Actions '##[error]' line is not a sign of a cargo-style failure, so it must not switch the excerpt into a strict mode that drops non-cargo error lines.

Every failed Actions step logs a ##[error] line, including npm and tsc failures. If that line counts as the first failure signal, the lines that mention an error are never kept, and a TypeScript or pytest error is lost. Keep ##[error] in a later pass, and test a tsc-style or pytest-style log with an Actions error line after it.

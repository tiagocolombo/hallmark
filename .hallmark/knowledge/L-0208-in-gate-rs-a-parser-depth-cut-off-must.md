---
id: L-0208
kind: rule
scope: ["src/gate.rs"]
lens: correctness
source: ["H-0066/F1"]
status: accepted
used: 0
---
# In gate.rs, a parser depth cut-off must record a suspect, never return with neither an op nor a suspect.

The strict push guard allows any command that yields no op and no suspect, so a silent early return at MAX_DEPTH lets a push through unhallmarked. Substitutions, eval, sh -c and heredocs all hit this cut-off. Past the limit, a -c or heredoc body should record too_deep, and a script or piped stdin should fall through to the suspect path. To check a change, nest a git push several eval layers deep and confirm the result carries a suspect.

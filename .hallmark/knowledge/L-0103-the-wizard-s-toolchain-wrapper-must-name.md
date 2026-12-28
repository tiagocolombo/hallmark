---
id: L-0103
kind: rule
scope: ["src/commands/wizard.rs"]
lens: correctness
source: ["H-0038/F2", "H-0038/F14"]
status: accepted
used: 0
---
# The wizard's toolchain wrapper must name a program that is on PATH and must wrap every command of a compound gate, because gates run through the shell and a wrapper on the first command alone breaks the rest.

Preselecting a wrapper such as mise, direnv, nix develop or devbox is only valid when that program is installed (gh::which), and direnv should never be preselected because it needs the .envrc to be allowed first. Gates run through sh -c, so a gate written as `cd web && npm test` or with a leading env assignment needs the wrapper applied to the whole command, not to its first word. A test should cover a compound gate and a file-only signal such as .tool-versions with no mise installed.

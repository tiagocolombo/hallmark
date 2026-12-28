---
id: L-0197
kind: rule
scope: ["src/condense/mod.rs", "tests/condense.rs"]
lens: correctness
source: ["H-0076/F1", "H-0076/F5", "H-0076/F6"]
status: accepted
used: 0
---
# Condense evidence detection must fail closed: a git diff, show or log under any shell wrapper or git global option passes verbatim, including global option values that contain spaces.

Evidence detection in src/condense/mod.rs must treat a command as evidence when any view of it finds a git diff, show or log subcommand: the raw argv, the words() split, and the aggressive whitespace split. Values of -C, --git-dir and -c can contain spaces (for example a quoted Windows or macOS path), so splitting on whitespace alone turns them into a fake subcommand. Shell wrappers such as bash -lc, sh -ec, zsh -ic, powershell -command, and operator-joined strings like cd x;git -C "/a b" diff must all be covered. Tests should include a single-string and an argv form for each case, and a case where a spaced option value sits inside a wrapper script, because that form was still missed in round 3.

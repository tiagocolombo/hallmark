---
id: L-0306
kind: rule
scope: ["src/web/**"]
lens: correctness
source: ["H-0088"]
status: accepted
used: 0
---
# hall web must put global flags such as --json before the subcommand arguments, never after, because a value after -- takes a trailing flag as an extra argument.

The web server builds the hall argv for each page command, and a value typed on the page can follow -- (for example config set or answer). --json is a global clap flag that run() finds anywhere in argv, but when it is appended after the arguments it is read as one more trailing value. Put global flags first (hall --json <args>) so the typed text is always the last thing in argv. Check that a new web command builder does this, and that tests/web.rs pins the order.

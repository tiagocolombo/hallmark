---
id: L-0296
kind: rule
scope: ["src/web/assets/**", "src/web/**"]
lens: correctness
source: ["H-0087/F5"]
status: accepted
used: 0
---
# A web page command that carries typed text must put that text after -- as a fixed argument, because run() reads any <...> in an argument as a placeholder.

Answers containing angle brackets such as Vec<String> reopen a template dialog, and answers starting with a dash fail clap parsing. Pass the user text after a -- separator and skip placeholder parsing for those calls. Check each option button and form that sends free text to a hall command.

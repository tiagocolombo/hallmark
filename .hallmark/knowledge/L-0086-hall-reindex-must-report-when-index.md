---
id: L-0086
kind: rule
scope: ["src/commands/status.rs", "src/index.rs"]
lens: operability
source: ["H-0034/F4"]
status: accepted
used: 0
---
# hall reindex must report when Index::rebuild skipped its work under another build's owner mark, and exit with the owner and the wait, not print a success line.

Index::rebuild returns early while a fresh mark from another build is present, and printing 'Rebuilt the index' in that case sends an on-call operator the wrong message. The rebuild should return a rebuilt flag, and the command should print the owner and next step, such as --force, when it is false. To tell whether it holds, run reindex while a fresh foreign mark exists and confirm the output says nothing was rebuilt.

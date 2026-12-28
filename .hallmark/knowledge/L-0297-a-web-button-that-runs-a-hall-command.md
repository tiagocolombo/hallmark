---
id: L-0297
kind: rule
scope: ["src/web/assets/**", "src/commands/library.rs"]
lens: correctness
source: ["H-0087/F6"]
status: accepted
used: 0
---
# A web button that runs a hall command expecting a file must pass the output path, since hall library export without --out only replies and writes nothing.

The page discards the reply and toasts done, so a person believes a file was saved when none was. Check that each button whose command writes to disk supplies its target path, and that the path comes from the person through the dialog.

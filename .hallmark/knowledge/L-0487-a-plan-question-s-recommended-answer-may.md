---
id: L-0487
kind: rule
scope: ["src/commands/status.rs", "src/index.rs", "src/web/assets/app.js"]
lens: correctness
source: ["H-0131/F1"]
status: accepted
used: 0
---
# A plan question's recommended answer may be promised as the default only when the question has a deadline, in every surface that words it.

Only a question with a deadline is applied by resume, so the inbox, the web page and the plan reply may say the default is used if nobody answers only in that case. The same wording must hold in the terminal app and notifications. Check the question's deadline field, not the recommended-answer field, before writing that promise.

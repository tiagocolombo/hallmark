---
id: L-0301
kind: rule
scope: ["src/web/assets/**"]
lens: correctness
source: ["H-0087/F17"]
status: accepted
used: 0
---
# The web page's rejection meter and its text must read the repo's max_rejects, never a hardcoded 3.

max_rejects is a repo setting read from config, so a page that assumes 3 shows a full, red meter too early for a repo that sets 5 and leaves a slot empty for a repo that sets 2. Check that any count of rejections or escalation wording in hall web's app.js takes the limit from the data the page is given. Falsify it by setting max_rejects to a value other than 3 and comparing the meter and the 'escalates' KPI text.

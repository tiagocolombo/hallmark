---
id: L-0303
kind: rule
scope: ["src/web/assets/app.js"]
lens: correctness
source: ["H-0087/F7"]
status: accepted
used: 0
---
# A 401 from the web API must mark the page locked before any empty-state text draws, so a stale token shows the unlock prompt.

hall web issues a new token each time it starts, and an old tab keeps the old token in sessionStorage. If the draw path reaches the 'no repositories, run hall init' text after the 401 has already locked the page, the person is sent to the wrong fix. Check that the api helper's unauthorized branch sets the locked state and that the draw function checks it before any repo-less message. This is in-page JS with no harness, so the check is by reading the code path.

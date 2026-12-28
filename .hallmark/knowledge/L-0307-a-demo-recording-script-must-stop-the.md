---
id: L-0307
kind: rule
scope: ["docs/images/tui-demo/web/record.js", "docs/images/tui-demo/record-web.sh"]
lens: operability
source: ["H-0089/F1"]
status: accepted
used: 0
---
# A demo recording script must stop the hall-demo animate process it spawned on every exit path, including a failed selector.

record.js starts hall-demo animate against the demo repos and then records through Puppeteer. A failed point() selector that calls process.exit without killing the player leaves the animate process holding its instance lock and appending journal events for minutes. Check that every error path kills the spawned player, and that a wrapper's trap covers the child as well as hall web. This finding was raised as minor and left open at close, so treat it as a known gap to re-check, not a settled fix.

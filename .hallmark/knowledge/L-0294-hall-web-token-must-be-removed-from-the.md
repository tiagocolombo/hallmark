---
id: L-0294
kind: rule
scope: ["src/web/**"]
lens: security_tenancy
source: ["H-0087/F4"]
status: accepted
used: 0
---
# HALL_WEB_TOKEN must be removed from the process environment right after it is read, and set again only on the replacement process during restart.

A token left in the environment is inherited by the daemon and by every claude -p run and gate, because the spawn scrub list and the runner do not strip it. Check that the read-and-remove happens before any thread starts, and that no child spawn path inherits the variable. A restart test should show the daemon start does not carry the token.

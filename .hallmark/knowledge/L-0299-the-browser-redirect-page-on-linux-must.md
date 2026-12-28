---
id: L-0299
kind: rule
scope: ["src/web/mod.rs"]
lens: operability
source: ["H-0087/F11"]
status: accepted
used: 0
---
# The browser redirect page on Linux must sit in a visible home directory, not under the hidden ~/.local/share, because snap-packaged browsers cannot read hidden paths.

Ubuntu's default Firefox snap has a home interface that blocks hidden directories, so the page opens as a file-not-found error. The directory should be set to 0700 and the file still created 0600 with create_new. Any move of the launch location should keep it visible and keep the permission setting.

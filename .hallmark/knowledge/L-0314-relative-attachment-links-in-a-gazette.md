---
id: L-0314
kind: rule
scope: ["src/web/assets/app.js", "src/gazette/html.rs"]
lens: correctness
source: ["H-0091/F6"]
status: accepted
used: 0
---
# Relative attachment links in a Gazette page must be rewritten in the web app's srcdoc frame, because the frame resolves them against the app's URL.

A page opened from disk resolves attachments/ links beside the page, but inside the web app's srcdoc iframe the same link opens the app's origin and returns 404. The web app must replace each non-image attachment anchor with the file name and its path on disk. When changing how html.rs writes attachment links, check that the web app's rewrite still matches the anchor format.

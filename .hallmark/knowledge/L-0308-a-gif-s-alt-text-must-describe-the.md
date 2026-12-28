---
id: L-0308
kind: rule
scope: ["README.md", "docs/index.html", "docs/images/README.md"]
lens: first_principles
source: ["H-0089/F2"]
status: accepted
used: 0
---
# A GIF's alt text must describe the recording a reader sees in every colour scheme, so a <picture> with a dark and light source needs alt text that fits both or is per source.

When a README or site uses a <picture> element that swaps a light and a dark GIF, a single img alt describes only one of them, and dark-mode readers get the wrong description. Check that the alt text names what each shown tour contains, or that each source has its own. This was raised as a nit and left open at close, so it is a checkable gap for later docs-image changes.

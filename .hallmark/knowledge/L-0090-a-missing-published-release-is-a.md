---
id: L-0090
kind: false-positive
scope: ["docs/install.md"]
lens: correctness
source: ["H-0035"]
status: accepted
used: 0
---
# A missing published release is a documented known state for the install docs, not a defect in the install instructions, once the docs say so explicitly.

Install docs that say no release exists yet, and point users to a source install, are accurate for this repository's current state. Do not flag the absence of release URLs or a Homebrew formula as broken links, provided the doc states the release is not yet published. Re-check this when a tag or release is first published, since the doc then needs the release channels added.

---
id: L-0269
kind: rule
scope: ["src/merger.rs", "src/ci.rs"]
lens: correctness
source: ["H-0083/F12"]
status: accepted
used: 0
---
# A CI-pending claim in the merger must end when the CI watch gives up, measured from the last ship with the same give-up constant the watch uses, because a PR whose checks never report otherwise claims its files forever.

Pending CI alone is not a reason to keep a claim. The merger's give-up check should compare the last ship time against ci::GIVE_UP_HOURS, since a ship resets the item's CI state. Test it with a PR whose paths-ignore filter means no check ever reports, and confirm a later PR on the same file is no longer held behind it after the window.

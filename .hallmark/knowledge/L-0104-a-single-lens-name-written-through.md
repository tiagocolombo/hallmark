---
id: L-0104
kind: rule
scope: ["src/settings.rs"]
lens: correctness
source: ["H-0038/F3"]
status: accepted
used: 0
---
# A single lens name written through config or the wizard must be stored as a one-item list, because a bare string reads back as all lenses.

The Lenses setting is either 'all' or a list. A bare string such as correctness is parsed as the all-lenses value, so the saved file and the reply both claim one lens while reviews run all seven. settings::parse should normalise one name to a list, and an integration test should check the stored form, not only the printed reply.

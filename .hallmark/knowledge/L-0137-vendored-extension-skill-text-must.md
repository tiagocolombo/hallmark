---
id: L-0137
kind: rule
scope: ["extensions/**", "src/extensions.rs"]
lens: correctness
source: ["H-0052/F4"]
status: accepted
used: 0
---
# Vendored extension skill text must reference only files the pack ships or the binary emits, so a step that names a missing script is a finding.

Third-party skill packs such as Matt Pocock's are vendored verbatim, and their SKILL.md files often point at helper scripts or templates that Hallmark does not copy. A reviewer should check every path a vendored skill names against the extensions/<pack>/ tree and the output of hall extensions show, and flag any reference that resolves to nothing for the agent that will read it. Flag it even when the step is only one line of a long procedure.

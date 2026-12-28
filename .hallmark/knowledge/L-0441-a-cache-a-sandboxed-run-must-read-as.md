---
id: L-0441
kind: rule
scope: ["docs/configuration.md", "docs/install.md", "plugin/skills/hallmark-setup/SKILL.md"]
lens: correctness
source: ["H-0118/F1"]
status: accepted
used: 0
---
# A cache a sandboxed run must read as well as write needs its path in both allow_write and allow_read, since allow_write alone leaves it writable but not readable.

A tool such as rustup's cargo starts from allow_read but cannot build when its cache is only in allow_write, because the cache's reads are still blocked. Docs and skill examples that list a cache under allow_write alone are a finding. Check any example that sets allow_write for a cache also names the matching allow_read path.

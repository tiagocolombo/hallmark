---
id: L-0440
kind: rule
scope: ["src/config.rs", "docs/configuration.md", "plugin/skills/hallmark-setup/SKILL.md"]
lens: security_tenancy
source: ["H-0118/F8", "H-0118/F12"]
status: accepted
used: 0
---
# Sandbox defaults, help text and examples must name ~/.cargo/registry and ~/.cargo/git, never ~/.cargo itself, for writable or readable cargo paths.

~/.cargo holds registry tokens and ~/.cargo/bin, so making it writable lets a sandboxed run replace cargo or hall. A doc comment on allow_write is the wizard's question and the hall config help, so an example there is copied by people. Upgrade notes must tell existing configs that list ~/.cargo to narrow it. Check every sandbox example in config.rs and the docs for a bare ~/.cargo.

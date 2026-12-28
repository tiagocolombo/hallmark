---
id: L-0393
kind: rule
scope: ["src/library/records.rs"]
lens: data_migrations
source: ["H-0106/F1"]
status: accepted
used: 0
---
# Before a committed records write replaces a base file, check the file belongs to this journal or store, because item and learning IDs are per clone.

Item IDs like H-0001 and learning IDs like L-0001 restart in every clone, so two clones of one repo with commit = true collide on the same committed paths. A base page or learning should be replaced or deleted only when its branch marker (the hall-item line) or its title matches this store's own record for that ID. Otherwise it belongs to another clone and must be left alone. Tests should cover a foreign file already on the base.

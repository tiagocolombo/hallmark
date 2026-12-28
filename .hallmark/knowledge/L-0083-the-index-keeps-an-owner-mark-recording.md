---
id: L-0083
kind: map
scope: ["src/index.rs", "src/commands/status.rs"]
lens: data_migrations
source: ["H-0034"]
status: accepted
used: 0
---
# The index keeps an owner mark recording the Item fields and sync time of the hall that last synced it; older and newer builds sync differently under that mark.

When the mark is fresh and names a newer field set, an older build still indexes events, advances offsets and upserts touched rows through upsert_item_merged, keeping JSON fields it does not know and setting items_stale. A newer build clears all tables and re-folds when the last writer was older or items_stale is set. hall reindex with --force overrides the owner check. Read this before changing the mark, the sync path, or the reindex command, since the ADR 0032 text describes these rules.

---
id: L-0186
kind: rule
scope: ["src/assayer/cache.rs"]
lens: correctness
source: ["H-0071/F1"]
status: accepted
used: 0
---
# A checks-cache file that is locked must be opened with read access as well as append, because on Windows LockFileEx refuses an append-only handle.

The gate-result cache in src/assayer/cache.rs locks its per-key .jsonl file through fs4. On Windows, Rust's append-only open gives FILE_APPEND_DATA without read or write-data access, and LockFileEx then fails with 'Access is denied', so every record fails there while macOS and Linux pass. Open the file with create, read and append, as journal::open_journal does. Review: a macOS-only test cannot catch this, so check the open mode itself.

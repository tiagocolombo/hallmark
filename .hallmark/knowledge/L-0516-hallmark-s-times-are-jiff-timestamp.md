---
id: L-0516
kind: map
scope: ["Cargo.toml", "src/index.rs"]
source: ["H-0138"]
status: accepted
used: 0
---
# Hallmark's times are jiff Timestamp values and durations are SignedDuration, since chrono was removed; text times use the index's rfc3339 helper.

Reviewers will meet jiff types where older code and docs say chrono or DateTime<Utc>, and that is expected after the migration. Serialised times keep the RFC 3339 form with a +00:00 offset so existing journal and index data still reads. A review should not flag the new library itself, only the arithmetic and formatting it does.

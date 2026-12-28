---
id: L-0077
kind: rule
scope: ["src/delivery.rs", "src/ci.rs"]
lens: correctness
source: ["H-0030/F1", "H-0030/F5"]
status: accepted
used: 0
---
# Before the Delivery office hands a red PR to the Fixer, it must re-check fresh checks for the not-started signature, because pr_checks records written before a field existed lack it and the CI watch may never re-record them.

The CI watch records a failed open PR once and then stops re-recording it, so an old pr_checks record without the newer not_started field stays as the only evidence. Any ci_next path must run the not-started check on fresh failing checks before spending a Fixer run or raising a ci_failed hold. Also note that ci::watched keeps a failure record only for 24h, so an outage record older than that is never re-read and never joins ci_down; F5 of H-0030 is still open for this case. A change to the CI record shape should be checked against both the legacy-record path and the 24h expiry.

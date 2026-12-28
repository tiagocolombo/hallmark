---
id: L-0091
kind: rule
scope: ["src/ci.rs"]
lens: operability
source: ["H-0030/F12", "H-0030/F15"]
status: accepted
used: 0
---
# The CI watch's outage re-check (records marked not_started) must not run the per-job Actions jobs lookup for every never-started job on every read, and an API error during that re-check must keep the outage rather than treat it as a real failure.

An account-wide spending limit can leave many open PRs with ten never-started jobs each, and each PR is read about once a minute. Running the job-start check on all of them every read costs far more REST calls than the token's hourly limit allows. Only a positive JobStart::Ran from the jobs API should end an outage, and a 403, rate limit or odd response should yield Unknown and keep the ci_down state. Check that any change to the re-check adds no per-job calls on every read, and that ci_next still skips items whose not_started is set so no fix run is spent on an outage.

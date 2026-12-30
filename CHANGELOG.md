# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.95](https://github.com/tiagocolombo/hallmark/compare/v0.3.94...v0.3.95) - 2026-12-30

### Added

- Fewer repeat reviews: the fixer checks its own diff ([#350](https://github.com/tiagocolombo/hallmark/pull/350))

## [0.3.94](https://github.com/tiagocolombo/hallmark/compare/v0.3.93...v0.3.94) - 2026-12-30

### Added

- Bench through to an accepted story, in CI ([#343](https://github.com/tiagocolombo/hallmark/pull/343))

## [0.3.93](https://github.com/tiagocolombo/hallmark/compare/v0.3.92...v0.3.93) - 2026-12-30

### Fixed

- The daemon comes back by itself after an update or a broken login service ([#345](https://github.com/tiagocolombo/hallmark/pull/345))

## [0.3.92](https://github.com/tiagocolombo/hallmark/compare/v0.3.91...v0.3.92) - 2026-12-30

### Fixed

- Pre-load nix develop env via read-only shim inside agy sandbox ([#342](https://github.com/tiagocolombo/hallmark/pull/342))

## [0.3.91](https://github.com/tiagocolombo/hallmark/compare/v0.3.90...v0.3.91) - 2026-12-30

### Added

- Explain the sandbox settings in the web app's Settings ([#341](https://github.com/tiagocolombo/hallmark/pull/341))

## [0.3.90](https://github.com/tiagocolombo/hallmark/compare/v0.3.89...v0.3.90) - 2026-12-30

### Fixed

- Merge PRs that are part of a GitHub stack ([#323](https://github.com/tiagocolombo/hallmark/pull/323))

## [0.3.89](https://github.com/tiagocolombo/hallmark/compare/v0.3.88...v0.3.89) - 2026-12-30

### Added

- Add `hall bench`, from an idea to an applied plan ([#338](https://github.com/tiagocolombo/hallmark/pull/338))

## [0.3.88](https://github.com/tiagocolombo/hallmark/compare/v0.3.87...v0.3.88) - 2026-12-30

### Added

- Scaffold the stack and set gates and registries ([#335](https://github.com/tiagocolombo/hallmark/pull/335))

## [0.3.87](https://github.com/tiagocolombo/hallmark/compare/v0.3.86...v0.3.87) - 2026-12-30

### Added

- Choose the exact Claude model in Settings ([#334](https://github.com/tiagocolombo/hallmark/pull/334))

## [0.3.86](https://github.com/tiagocolombo/hallmark/compare/v0.3.85...v0.3.86) - 2026-12-30

### Added

- Add hooks, skills, MCP, and setup parity for all engines ([#332](https://github.com/tiagocolombo/hallmark/pull/332))

## [0.3.85](https://github.com/tiagocolombo/hallmark/compare/v0.3.84...v0.3.85) - 2026-12-30

### Fixed

- Check all configured engines in hall doctor ([#314](https://github.com/tiagocolombo/hallmark/pull/314))

## [0.3.84](https://github.com/tiagocolombo/hallmark/compare/v0.3.83...v0.3.84) - 2026-12-30

### Fixed

- Re-check held PRs for conflicts with their base ([#324](https://github.com/tiagocolombo/hallmark/pull/324))

## [0.3.83](https://github.com/tiagocolombo/hallmark/compare/v0.3.82...v0.3.83) - 2026-12-30

### Fixed

- Let the fixer finish what an interrupted run left ([#327](https://github.com/tiagocolombo/hallmark/pull/327))

## [0.3.82](https://github.com/tiagocolombo/hallmark/compare/v0.3.81...v0.3.82) - 2026-12-30

### Other

- update Cargo.lock dependencies

## [0.3.81](https://github.com/tiagocolombo/hallmark/compare/v0.3.80...v0.3.81) - 2026-12-29

### Fixed

- Submit a fixer's finished findings when others stay open ([#316](https://github.com/tiagocolombo/hallmark/pull/316))

## [0.3.80](https://github.com/tiagocolombo/hallmark/compare/v0.3.79...v0.3.80) - 2026-12-29

### Fixed

- Fix macOS CI timeouts and run tests under 5 minutes ([#315](https://github.com/tiagocolombo/hallmark/pull/315))

## [0.3.79](https://github.com/tiagocolombo/hallmark/compare/v0.3.78...v0.3.79) - 2026-12-29

### Added

- Guided setup and settings in the web app, starting with engines ([#309](https://github.com/tiagocolombo/hallmark/pull/309))

## [0.3.78](https://github.com/tiagocolombo/hallmark/compare/v0.3.77...v0.3.78) - 2026-12-29

### Added

- Answer, apply and accept without a terminal ([#311](https://github.com/tiagocolombo/hallmark/pull/311))

## [0.3.77](https://github.com/tiagocolombo/hallmark/compare/v0.3.76...v0.3.77) - 2026-12-29

### Fixed

- *(deps)* upgrade tiny_http to 0.12.2 for two security advisories ([#317](https://github.com/tiagocolombo/hallmark/pull/317))

## [0.3.76](https://github.com/tiagocolombo/hallmark/compare/v0.3.75...v0.3.76) - 2026-12-29

### Added

- Let headless agy runs execute gates and dev commands ([#312](https://github.com/tiagocolombo/hallmark/pull/312))

## [0.3.75](https://github.com/tiagocolombo/hallmark/compare/v0.3.74...v0.3.75) - 2026-12-29

### Added

- Default added repositories to autopilot ([#307](https://github.com/tiagocolombo/hallmark/pull/307))

## [0.3.74](https://github.com/tiagocolombo/hallmark/compare/v0.3.73...v0.3.74) - 2026-12-29

### Added

- Create and plan a first project from Welcome ([#299](https://github.com/tiagocolombo/hallmark/pull/299))

## [0.3.73](https://github.com/tiagocolombo/hallmark/compare/v0.3.72...v0.3.73) - 2026-12-29

### Added

- Fix agy headless command permissions ([#302](https://github.com/tiagocolombo/hallmark/pull/302))

## [0.3.72](https://github.com/tiagocolombo/hallmark/compare/v0.3.71...v0.3.72) - 2026-12-29

### Added

- Let an Architect pick a new project's stack ([#298](https://github.com/tiagocolombo/hallmark/pull/298))

## [0.3.71](https://github.com/tiagocolombo/hallmark/compare/v0.3.70...v0.3.71) - 2026-12-28

### Fixed

- Fix Codex fallback and show engine switches ([#294](https://github.com/tiagocolombo/hallmark/pull/294))

## [0.3.70](https://github.com/tiagocolombo/hallmark/compare/v0.3.69...v0.3.70) - 2026-12-28

### Added

- Hand over to a session, and turn on for new projects ([#275](https://github.com/tiagocolombo/hallmark/pull/275))

## [0.3.69](https://github.com/tiagocolombo/hallmark/compare/v0.3.68...v0.3.69) - 2026-12-28

### Added

- Accept a merged story ([#289](https://github.com/tiagocolombo/hallmark/pull/289))

## [0.3.68](https://github.com/tiagocolombo/hallmark/compare/v0.3.67...v0.3.68) - 2026-12-28

### Added

- Merge into a moved base and wait for a clean one ([#283](https://github.com/tiagocolombo/hallmark/pull/283))

## [0.3.67](https://github.com/tiagocolombo/hallmark/compare/v0.3.66...v0.3.67) - 2026-12-28

### Added

- *(verify)* protocol spec loop, executable verifier, and live verify skill (ADR 0098) ([#281](https://github.com/tiagocolombo/hallmark/pull/281))

## [0.3.66](https://github.com/tiagocolombo/hallmark/compare/v0.3.65...v0.3.66) - 2026-12-28

### Added

- multi-provider AI engines, direct API loop, MCP server, git hooks, and factory audit ([#280](https://github.com/tiagocolombo/hallmark/pull/280))

## [0.3.65](https://github.com/tiagocolombo/hallmark/compare/v0.3.64...v0.3.65) - 2026-12-28

### Added

- *(spec)* built-in zero-JVM TLA+ verification and locked contracts (ADR 0097) ([#270](https://github.com/tiagocolombo/hallmark/pull/270))

### Fixed

- Move a stacked item onto the base once its lower PR merged ([#282](https://github.com/tiagocolombo/hallmark/pull/282))

## [0.3.64](https://github.com/tiagocolombo/hallmark/compare/v0.3.63...v0.3.64) - 2026-12-28

### Fixed

- Ignore CI runs that a newer run replaced ([#278](https://github.com/tiagocolombo/hallmark/pull/278))

## [0.3.63](https://github.com/tiagocolombo/hallmark/compare/v0.3.62...v0.3.63) - 2026-12-28

### Added

- Start backlog items by themselves on autopilot ([#272](https://github.com/tiagocolombo/hallmark/pull/272))

## [0.3.62](https://github.com/tiagocolombo/hallmark/compare/v0.3.61...v0.3.62) - 2026-12-28

### Added

- Plan a new project's brief when it is created ([#274](https://github.com/tiagocolombo/hallmark/pull/274))

## [0.3.61](https://github.com/tiagocolombo/hallmark/compare/v0.3.60...v0.3.61) - 2026-12-28

### Fixed

- Keep the scroll position when hall web refreshes ([#271](https://github.com/tiagocolombo/hallmark/pull/271))

## [0.3.60](https://github.com/tiagocolombo/hallmark/compare/v0.3.59...v0.3.60) - 2026-12-27

### Added

- Build an unattended item with a headless run ([#268](https://github.com/tiagocolombo/hallmark/pull/268))

## [0.3.59](https://github.com/tiagocolombo/hallmark/compare/v0.3.58...v0.3.59) - 2026-12-27

### Added

- Ship new projects' items by local fast-forward ([#266](https://github.com/tiagocolombo/hallmark/pull/266))

## [0.3.58](https://github.com/tiagocolombo/hallmark/compare/v0.3.57...v0.3.58) - 2026-12-27

### Added

- the fixer runs the related tests, the checks run them all ([#264](https://github.com/tiagocolombo/hallmark/pull/264))

## [0.3.57](https://github.com/tiagocolombo/hallmark/compare/v0.3.56...v0.3.57) - 2026-12-27

### Other

- run what a change can break ([#261](https://github.com/tiagocolombo/hallmark/pull/261))

## [0.3.56](https://github.com/tiagocolombo/hallmark/compare/v0.3.55...v0.3.56) - 2026-12-27

### Other

- make the suite faster without losing coverage ([#259](https://github.com/tiagocolombo/hallmark/pull/259))

## [0.3.55](https://github.com/tiagocolombo/hallmark/compare/v0.3.54...v0.3.55) - 2026-12-27

### Fixed

- migrate chrono to jiff, keep ureq on ring, and fix Scorecard alerts ([#213](https://github.com/tiagocolombo/hallmark/pull/213))

## [0.3.54](https://github.com/tiagocolombo/hallmark/compare/v0.3.53...v0.3.54) - 2026-12-27

### Other

- update Cargo.lock dependencies

## [0.3.53](https://github.com/tiagocolombo/hallmark/compare/v0.3.52...v0.3.53) - 2026-12-27

### Fixed

- Plan against the base branch, not the main checkout ([#254](https://github.com/tiagocolombo/hallmark/pull/254))

## [0.3.52](https://github.com/tiagocolombo/hallmark/compare/v0.3.51...v0.3.52) - 2026-12-27

### Added

- score the planning method in the PM eval ([#252](https://github.com/tiagocolombo/hallmark/pull/252))

## [0.3.51](https://github.com/tiagocolombo/hallmark/compare/v0.3.50...v0.3.51) - 2026-12-27

### Added

- Show what planning cost on each item. When hall new or hall plan apply … ([#250](https://github.com/tiagocolombo/hallmark/pull/250))

## [0.3.50](https://github.com/tiagocolombo/hallmark/compare/v0.3.49...v0.3.50) - 2026-12-27

### Added

- Plan a story that is too large for one review as slices. When the Lead'… ([#248](https://github.com/tiagocolombo/hallmark/pull/248))

## [0.3.49](https://github.com/tiagocolombo/hallmark/compare/v0.3.48...v0.3.49) - 2026-12-27

### Added

- Let the PM ask the person before it writes criteria, ADR 0068 step 4 (g… ([#246](https://github.com/tiagocolombo/hallmark/pull/246))

## [0.3.48](https://github.com/tiagocolombo/hallmark/compare/v0.3.47...v0.3.48) - 2026-12-27

### Added

- Show a planned item's details in hall web. Opening any item from the Ka… ([#242](https://github.com/tiagocolombo/hallmark/pull/242))

## [0.3.47](https://github.com/tiagocolombo/hallmark/compare/v0.3.46...v0.3.47) - 2026-12-27

### Added

- Add `hall plan apply` to create a plan's items ([#243](https://github.com/tiagocolombo/hallmark/pull/243))

## [0.3.46](https://github.com/tiagocolombo/hallmark/compare/v0.3.45...v0.3.46) - 2026-12-27

### Added

- Add the backlog, with hall start and a WIP limit ([#240](https://github.com/tiagocolombo/hallmark/pull/240))

## [0.3.45](https://github.com/tiagocolombo/hallmark/compare/v0.3.44...v0.3.45) - 2026-12-27

### Added

- Add `hall plan` to make and show a plan for many requests ([#236](https://github.com/tiagocolombo/hallmark/pull/236))

## [0.3.44](https://github.com/tiagocolombo/hallmark/compare/v0.3.43...v0.3.44) - 2026-12-27

### Added

- the reviewer looks for wasted CPU, memory and model runs ([#234](https://github.com/tiagocolombo/hallmark/pull/234))

## [0.3.43](https://github.com/tiagocolombo/hallmark/compare/v0.3.42...v0.3.43) - 2026-12-27

### Fixed

- Web diff tab: only the item's changes, and keep the scroll position ([#231](https://github.com/tiagocolombo/hallmark/pull/231))

## [0.3.42](https://github.com/tiagocolombo/hallmark/compare/v0.3.41...v0.3.42) - 2026-12-27

### Other

- Docs: 0.4 plans grooming before M1 ([#230](https://github.com/tiagocolombo/hallmark/pull/230))

## [0.3.41](https://github.com/tiagocolombo/hallmark/compare/v0.3.40...v0.3.41) - 2026-12-27

### Added

- hall eval --role pm: score the planner on labelled requests ([#229](https://github.com/tiagocolombo/hallmark/pull/229))

## [0.3.40](https://github.com/tiagocolombo/hallmark/compare/v0.3.39...v0.3.40) - 2026-12-26

### Other

- Docs: the 0.4 plan, ADRs 0076-0087 and 0092, and spikes ([#224](https://github.com/tiagocolombo/hallmark/pull/224))

## [0.3.39](https://github.com/tiagocolombo/hallmark/compare/v0.3.38...v0.3.39) - 2026-12-26

### Fixed

- hall web lists every open item when the main checkout is one (hall status --open) ([#225](https://github.com/tiagocolombo/hallmark/pull/225))

## [0.3.38](https://github.com/tiagocolombo/hallmark/compare/v0.3.37...v0.3.38) - 2026-12-25

### Other

- update Rust dependencies ([#222](https://github.com/tiagocolombo/hallmark/pull/222))

## [0.3.37](https://github.com/tiagocolombo/hallmark/compare/v0.3.36...v0.3.37) - 2026-12-23

### Added

- sweep_branches moves a finished item's branch to refs/hallmark/items/<id> ([#207](https://github.com/tiagocolombo/hallmark/pull/207))

## [0.3.36](https://github.com/tiagocolombo/hallmark/compare/v0.3.35...v0.3.36) - 2026-12-22

### Added

- assay_dir sets where the Assay Office keeps its check and review checkouts ([#205](https://github.com/tiagocolombo/hallmark/pull/205))

## [0.3.35](https://github.com/tiagocolombo/hallmark/compare/v0.3.34...v0.3.35) - 2026-12-11

### Fixed

- Headless runs can run toolchains installed under the home directory ([#210](https://github.com/tiagocolombo/hallmark/pull/210))

## [0.3.34](https://github.com/tiagocolombo/hallmark/compare/v0.3.33...v0.3.34) - 2026-12-11

### Added

- Projects: a registry hall can create and add (hall project) ([#208](https://github.com/tiagocolombo/hallmark/pull/208))

## [0.3.33](https://github.com/tiagocolombo/hallmark/compare/v0.3.32...v0.3.33) - 2026-12-11

### Other

- update Cargo.lock dependencies

## [0.3.32](https://github.com/tiagocolombo/hallmark/compare/v0.3.31...v0.3.32) - 2026-11-28

### Fixed

- Daemon: check each repo once a round, and log a missing one once ([#200](https://github.com/tiagocolombo/hallmark/pull/200))

## [0.3.31](https://github.com/tiagocolombo/hallmark/compare/v0.3.30...v0.3.31) - 2026-11-27

### Other

- ADR 0075, designs before building ([#198](https://github.com/tiagocolombo/hallmark/pull/198))

## [0.3.30](https://github.com/tiagocolombo/hallmark/compare/v0.3.29...v0.3.30) - 2026-11-27

### Added

- hall ps, hall kill, hall web -d/-l/--kill ([#191](https://github.com/tiagocolombo/hallmark/pull/191))

## [0.3.29](https://github.com/tiagocolombo/hallmark/compare/v0.3.28...v0.3.29) - 2026-11-27

### Added

- Kanban view on the hall web floor ([#195](https://github.com/tiagocolombo/hallmark/pull/195))

## [0.3.28](https://github.com/tiagocolombo/hallmark/compare/v0.3.27...v0.3.28) - 2026-11-26

### Fixed

- Daemon: survive an open-file burst instead of stopping silently ([#193](https://github.com/tiagocolombo/hallmark/pull/193))

## [0.3.27](https://github.com/tiagocolombo/hallmark/compare/v0.3.26...v0.3.27) - 2026-11-26

### Added

- Merger: the reviewer's needs_person can note instead of hold ([#190](https://github.com/tiagocolombo/hallmark/pull/190))

## [0.3.26](https://github.com/tiagocolombo/hallmark/compare/v0.3.25...v0.3.26) - 2026-11-26

### Added

- Planning: a PM and a Lead plan a request against the board ([#188](https://github.com/tiagocolombo/hallmark/pull/188))

## [0.3.25](https://github.com/tiagocolombo/hallmark/compare/v0.3.24...v0.3.25) - 2026-11-26

### Fixed

- Fixer recovery on check failures ([#186](https://github.com/tiagocolombo/hallmark/pull/186))

## [0.3.24](https://github.com/tiagocolombo/hallmark/compare/v0.3.23...v0.3.24) - 2026-11-25

### Added

- Repos without CI: no merge pause, and commit the librarian's output ([#180](https://github.com/tiagocolombo/hallmark/pull/180))

## [0.3.23](https://github.com/tiagocolombo/hallmark/compare/v0.3.22...v0.3.23) - 2026-11-25

### Added

- Threads: agent conversations, Stack Overflow style, in the CLI and hall web ([#182](https://github.com/tiagocolombo/hallmark/pull/182))

## [0.3.22](https://github.com/tiagocolombo/hallmark/compare/v0.3.21...v0.3.22) - 2026-11-25

### Other

- update Cargo.lock dependencies

## [0.3.21](https://github.com/tiagocolombo/hallmark/compare/v0.3.20...v0.3.21) - 2026-11-23

### Fixed

- build aarch64-apple-darwin releases on macos-15 ([#178](https://github.com/tiagocolombo/hallmark/pull/178))

## [0.3.20](https://github.com/tiagocolombo/hallmark/compare/v0.3.19...v0.3.20) - 2026-11-23

### Fixed

- Fix RUSTSEC-2026-0459 and RUSTSEC-2026-0592: bump libsqlite3-sys and url ([#176](https://github.com/tiagocolombo/hallmark/pull/176))

## [0.3.19](https://github.com/tiagocolombo/hallmark/compare/v0.3.18...v0.3.19) - 2026-11-22

### Fixed

- a closed issue named by `Blocked by #N` no longer holds a PR back ([#161](https://github.com/tiagocolombo/hallmark/pull/161))
- `hall new --issue N` returns the live item that already tracks issue N ([#160](https://github.com/tiagocolombo/hallmark/pull/160))
- read `mise exec --` and `devbox run --` as wrappers in the push guard ([#159](https://github.com/tiagocolombo/hallmark/pull/159))

### Other

- bump the cargo group across 1 directory with 3 updates ([#162](https://github.com/tiagocolombo/hallmark/pull/162))

## [0.3.18](https://github.com/tiagocolombo/hallmark/compare/v0.3.17...v0.3.18) - 2026-10-27

### Added

- hall eval replays today's reviewer on reverted changes ([#147](https://github.com/tiagocolombo/hallmark/pull/147))

## [0.3.17](https://github.com/tiagocolombo/hallmark/compare/v0.3.16...v0.3.17) - 2026-10-27

### Added

- Risk tiers for the merger: paths and the reviewer can require a person's approval before a PR merges ([#145](https://github.com/tiagocolombo/hallmark/pull/145))

## [0.3.16](https://github.com/tiagocolombo/hallmark/compare/v0.3.15...v0.3.16) - 2026-10-27

### Added

- A verifier run refutes the reviewer's blocking findings before the fixer sees them ([#144](https://github.com/tiagocolombo/hallmark/pull/144))

## [0.3.15](https://github.com/tiagocolombo/hallmark/compare/v0.3.14...v0.3.15) - 2026-10-27

### Added

- A security-only review pass on changes that touch security_review paths ([#143](https://github.com/tiagocolombo/hallmark/pull/143))

## [0.3.14](https://github.com/tiagocolombo/hallmark/compare/v0.3.13...v0.3.14) - 2026-10-27

### Added

- Findings can be marked pre-existing: reported, never blocking, not the author's to fix ([#141](https://github.com/tiagocolombo/hallmark/pull/141))

## [0.3.13](https://github.com/tiagocolombo/hallmark/compare/v0.3.12...v0.3.13) - 2026-10-27

### Added

- A reverted PR is a signal: recorded on the item, notified, and distilled by the librarian ([#139](https://github.com/tiagocolombo/hallmark/pull/139))

## [0.3.12](https://github.com/tiagocolombo/hallmark/compare/v0.3.11...v0.3.12) - 2026-10-27

### Added

- Review notes say what failure looks like and which paths to skip; a nit cap in the ledger ([#136](https://github.com/tiagocolombo/hallmark/pull/136))

## [0.3.11](https://github.com/tiagocolombo/hallmark/compare/v0.3.10...v0.3.11) - 2026-10-27

### Added

- On the last round before escalation the reviewer says whether the approach is wrong ([#135](https://github.com/tiagocolombo/hallmark/pull/135))

## [0.3.10](https://github.com/tiagocolombo/hallmark/compare/v0.3.9...v0.3.10) - 2026-10-27

### Added

- PR description says how the change was tested and how to revert it ([#133](https://github.com/tiagocolombo/hallmark/pull/133))

## [0.3.9](https://github.com/tiagocolombo/hallmark/compare/v0.3.8...v0.3.9) - 2026-10-27

### Added

- hall stats: rounds to approval, finding outcomes and reviewer noise ([#131](https://github.com/tiagocolombo/hallmark/pull/131))

## [0.3.8](https://github.com/tiagocolombo/hallmark/compare/v0.3.7...v0.3.8) - 2026-10-27

### Fixed

- A session limit pauses the loop and can be retried at once ([#129](https://github.com/tiagocolombo/hallmark/pull/129))

## [0.3.7](https://github.com/tiagocolombo/hallmark/compare/v0.3.6...v0.3.7) - 2026-10-27

### Added

- Setup wizard on hall init and the first hall setup ([#127](https://github.com/tiagocolombo/hallmark/pull/127))

## [0.3.6](https://github.com/tiagocolombo/hallmark/compare/v0.3.5...v0.3.6) - 2026-10-23

### Fixed

- Windows: child commands inherit no console window ([#119](https://github.com/tiagocolombo/hallmark/pull/119)) ([#124](https://github.com/tiagocolombo/hallmark/pull/124))

## [0.3.5](https://github.com/tiagocolombo/hallmark/compare/v0.3.4...v0.3.5) - 2026-10-23

### Added

- Sandbox every headless claude run ([#121](https://github.com/tiagocolombo/hallmark/pull/121))

## [0.3.4](https://github.com/tiagocolombo/hallmark/compare/v0.3.3...v0.3.4) - 2026-10-23

### Added

- The Gazette: a newspaper page for each finished item ([#120](https://github.com/tiagocolombo/hallmark/pull/120))

## [0.3.3](https://github.com/tiagocolombo/hallmark/compare/v0.3.2...v0.3.3) - 2026-10-22

### Other

- update Cargo.lock dependencies

## [0.3.2](https://github.com/tiagocolombo/hallmark/compare/v0.3.1...v0.3.2) - 2026-10-18

### Other

- light-theme GIFs of the terminal app and hall web ([#114](https://github.com/tiagocolombo/hallmark/pull/114))

## [0.3.1](https://github.com/tiagocolombo/hallmark/compare/v0.3.0...v0.3.1) - 2026-10-18

### Fixed

- hall web puts --json before the args, so a saved setting is just its value ([#112](https://github.com/tiagocolombo/hallmark/pull/112))

## [0.3.0](https://github.com/tiagocolombo/hallmark/compare/v0.2.19...v0.3.0) - 2026-10-18

### Added

- [**breaking**] hall web: a local web app for every hall command ([#110](https://github.com/tiagocolombo/hallmark/pull/110))

## [0.2.19](https://github.com/tiagocolombo/hallmark/compare/v0.2.18...v0.2.19) - 2026-10-18

### Other

- Docs pass: every page shows the latest features, with a new Inside the Hall animation ([#108](https://github.com/tiagocolombo/hallmark/pull/108))

## [0.2.18](https://github.com/tiagocolombo/hallmark/compare/v0.2.17...v0.2.18) - 2026-10-18

### Added

- The merger can merge a clean, green PR without rebasing it, and stops the line when its base goes red ([#102](https://github.com/tiagocolombo/hallmark/pull/102))

## [0.2.17](https://github.com/tiagocolombo/hallmark/compare/v0.2.16...v0.2.17) - 2026-10-18

### Added

- L3: gates get their own timeout ([#75](https://github.com/tiagocolombo/hallmark/pull/75))

## [0.2.16](https://github.com/tiagocolombo/hallmark/compare/v0.2.15...v0.2.16) - 2026-10-18

### Added

- The terminal app shows the merge queue when the merger is on ([#92](https://github.com/tiagocolombo/hallmark/pull/92))

## [0.2.15](https://github.com/tiagocolombo/hallmark/compare/v0.2.14...v0.2.15) - 2026-10-18

### Added

- G2: hall verdict refuses agent actors ([#74](https://github.com/tiagocolombo/hallmark/pull/74))

## [0.2.14](https://github.com/tiagocolombo/hallmark/compare/v0.2.13...v0.2.14) - 2026-10-18

### Added

- C1: condenser library for command output ([#73](https://github.com/tiagocolombo/hallmark/pull/73))

## [0.2.13](https://github.com/tiagocolombo/hallmark/compare/v0.2.12...v0.2.13) - 2026-10-18

### Added

- L1: default budgets and a cap on failed check rounds ([#72](https://github.com/tiagocolombo/hallmark/pull/72))

## [0.2.12](https://github.com/tiagocolombo/hallmark/compare/v0.2.11...v0.2.12) - 2026-10-18

### Added

- T10: default per-run budgets per role ([#71](https://github.com/tiagocolombo/hallmark/pull/71))

## [0.2.11](https://github.com/tiagocolombo/hallmark/compare/v0.2.10...v0.2.11) - 2026-10-18

### Added

- T2: cache gate results by tree ([#70](https://github.com/tiagocolombo/hallmark/pull/70))

## [0.2.10](https://github.com/tiagocolombo/hallmark/compare/v0.2.9...v0.2.10) - 2026-10-18

### Added

- T12: Library briefing scales with review effort ([#68](https://github.com/tiagocolombo/hallmark/pull/68))

## [0.2.9](https://github.com/tiagocolombo/hallmark/compare/v0.2.8...v0.2.9) - 2026-10-18

### Added

- T11: headless hall log shows verdicts, fixes and checks ([#69](https://github.com/tiagocolombo/hallmark/pull/69))

## [0.2.8](https://github.com/tiagocolombo/hallmark/compare/v0.2.7...v0.2.8) - 2026-10-18

### Added

- *(extensions)* load the fixer's extension skills by trigger (T5) ([#66](https://github.com/tiagocolombo/hallmark/pull/66))

## [0.2.7](https://github.com/tiagocolombo/hallmark/compare/v0.2.6...v0.2.7) - 2026-10-18

### Fixed

- *(config)* remove the unused reviewer key (L2) ([#65](https://github.com/tiagocolombo/hallmark/pull/65))

## [0.2.6](https://github.com/tiagocolombo/hallmark/compare/v0.2.5...v0.2.6) - 2026-10-18

### Added

- A person's reasons reach the agent's next prompt ([#64](https://github.com/tiagocolombo/hallmark/pull/64))

## [0.2.5](https://github.com/tiagocolombo/hallmark/compare/v0.2.4...v0.2.5) - 2026-10-18

### Added

- The merge queue owns the update: rebase each PR once, at its turn, in lanes ([#89](https://github.com/tiagocolombo/hallmark/pull/89))

## [0.2.4](https://github.com/tiagocolombo/hallmark/compare/v0.2.3...v0.2.4) - 2026-10-17

### Added

- A rebase keeps its approval: carry it or review only the resolution ([#87](https://github.com/tiagocolombo/hallmark/pull/87))

## [0.2.3](https://github.com/tiagocolombo/hallmark/compare/v0.2.2...v0.2.3) - 2026-10-17

### Fixed

- G1: push gate verifies the hallmark note ([#67](https://github.com/tiagocolombo/hallmark/pull/67))

## [0.2.2](https://github.com/tiagocolombo/hallmark/compare/v0.2.1...v0.2.2) - 2026-10-17

### Added

- G4: gate parser closes the blocklist holes ([#76](https://github.com/tiagocolombo/hallmark/pull/76))

## [0.2.1](https://github.com/tiagocolombo/hallmark/compare/v0.2.0...v0.2.1) - 2026-10-17

### Fixed

- a wait error or early wake is not a run timeout ([#77](https://github.com/tiagocolombo/hallmark/pull/77))

## [0.2.0](https://github.com/tiagocolombo/hallmark/compare/v0.1.7...v0.2.0) - 2026-10-17

### Added

- The merger: merge green, hallmarked PRs in dependency order (dark factory) ([#82](https://github.com/tiagocolombo/hallmark/pull/82))

## [0.1.7](https://github.com/tiagocolombo/hallmark/compare/v0.1.6...v0.1.7) - 2026-10-17

### Fixed

- Release pipeline green: rustls advisories, a Windows test race, bump docs ([#80](https://github.com/tiagocolombo/hallmark/pull/80))

## [0.1.6](https://github.com/tiagocolombo/hallmark/compare/v0.1.5...v0.1.6) - 2026-10-17

### Fixed

- A CI fix request clears when the PR's checks go green ([#78](https://github.com/tiagocolombo/hallmark/pull/78))

## [0.1.5](https://github.com/tiagocolombo/hallmark/compare/v0.1.4...v0.1.5) - 2026-10-14

### Fixed

- hall ready keeps a pending rebase until the branch is on its base ([#61](https://github.com/tiagocolombo/hallmark/pull/61))

## [0.1.4](https://github.com/tiagocolombo/hallmark/compare/v0.1.3...v0.1.4) - 2026-10-14

### Added

- Watch background runs live: hall trace ([#55](https://github.com/tiagocolombo/hallmark/pull/55))

## [0.1.3](https://github.com/tiagocolombo/hallmark/compare/v0.1.2...v0.1.3) - 2026-10-14

### Fixed

- A PR update that half-succeeded no longer sticks its item ([#59](https://github.com/tiagocolombo/hallmark/pull/59))

## [0.1.2](https://github.com/tiagocolombo/hallmark/compare/v0.1.1...v0.1.2) - 2026-10-13

### Fixed

- Remove an item's worktree when it closes; keep the Library out of worktrees ([#56](https://github.com/tiagocolombo/hallmark/pull/56))

## [0.1.1](https://github.com/tiagocolombo/hallmark/compare/v0.1.0...v0.1.1) - 2026-10-13

### Added

- terminal app explains what waits and offers only the actions that fit ([#53](https://github.com/tiagocolombo/hallmark/pull/53))
- PR descriptions: What, Why and How; the review goes in comments ([#52](https://github.com/tiagocolombo/hallmark/pull/52))
- Extensions: Matt Pocock's skills for Hallmark's roles ([#51](https://github.com/tiagocolombo/hallmark/pull/51))

### Fixed

- Auto-release every merge to main ([#54](https://github.com/tiagocolombo/hallmark/pull/54))

## [0.1.0](https://github.com/tiagocolombo/hallmark/releases/tag/v0.1.0) - 2026-10-12

### Added

- Semver releases from conventional commits; hall update shows versions ([#46](https://github.com/tiagocolombo/hallmark/pull/46))
- a Delivery lane on the TUI board for PRs the Delivery office watches ([#31](https://github.com/tiagocolombo/hallmark/pull/31))
- hall budget --grant lets the loop go past the daily cap today ([#17](https://github.com/tiagocolombo/hallmark/pull/17))
- hall setup puts hall on PATH, and hall doctor checks it
- hall setup does every step in one command
- hall hud, one call for the Claude Code heads-up display
- model fallback per role, and gh on the ship command's PATH
- Hallmark's icon on desktop notifications
- hall retry releases a held item; intake passes StructuredOutput in allowed tools
- budgets, resume on answer, notifications and the status line
- *(library)* learnings, base-branch store, FTS5 and qmd search, briefings, librarian and hall library
- the shipper, hall export and hall history
- Front Desk intake splits requests into parallel parts, hall merge, follow-up items
- *(assayer)* checks, the principal engineer's review and hall verdict
- *(tui)* the terminal app: board, journal replay, findings, history, live, usage and repos
- hall setup claude --statusline, full plugin extraction and next steps
- the daemon loop, start/stop/status, pauses and the watchman
- hall fixed and the fixer worker (Repair Shop)
- runner::request and budget Stop::progress for every worker
- Stage 2 foundation: runner, findings, leases, typed config and command stubs
- hall binary, agent contract, journal, hooks and plugin skeleton

### Fixed

- the Delivery office's conflict run can finish the rebase ([#30](https://github.com/tiagocolombo/hallmark/pull/30))
- a hallmarked update whose PR merged with it closes instead of waiting for you ([#28](https://github.com/tiagocolombo/hallmark/pull/28))
- a completed run that mentions rate limits doesn't pause the daemon ([#7](https://github.com/tiagocolombo/hallmark/pull/7))
- *(doctor)* check that the daemon runs
- pass shell commands to cmd.exe verbatim on Windows
- polish from the live end-to-end run
- isolate every headless run and count its usage once
- *(library)* let --json-schema runs work live: no $schema key, StructuredOutput in the librarian's tools
- *(assayer)* hall findings gives check logs relative to the item dir
- *(tui)* ring the bell only after a redraw
- make the intake plan work with real claude -p runs
- the fixer finds hall on PATH and can fill its schema
- *(assayer)* structured output for the principal engineer, found live
- *(test)* use real directories in the gate path test so it passes on Windows
- let auto-accepting sessions edit their item's worktree

### Other

- test-first review, repo skills and the name on the site and README ([#50](https://github.com/tiagocolombo/hallmark/pull/50))
- Test-first, principal-level review skills ([#44](https://github.com/tiagocolombo/hallmark/pull/44))
- Repo skill overrides from .hallmark/skills ([#45](https://github.com/tiagocolombo/hallmark/pull/45))
- Index heals item rows an older hall folded without every event ([#43](https://github.com/tiagocolombo/hallmark/pull/43))
- serve the landing page at hallmark.colombo.dev ([#42](https://github.com/tiagocolombo/hallmark/pull/42))
- Configurable setup: hall config and hall setup --interactive ([#39](https://github.com/tiagocolombo/hallmark/pull/39))
- Delivery watches PRs closely ([#38](https://github.com/tiagocolombo/hallmark/pull/38))
- Fresh base for new items; only escalations reach your office ([#29](https://github.com/tiagocolombo/hallmark/pull/29))
- Professional public README, contributing, security and docs ([#33](https://github.com/tiagocolombo/hallmark/pull/33))
- Old hall processes never clobber the index; the terminal app restarts on update ([#32](https://github.com/tiagocolombo/hallmark/pull/32))
- Your office: drop an entry's item, or every item waiting ([#26](https://github.com/tiagocolombo/hallmark/pull/26))
- Delivery office, rebase before PR, scoped Hallmark rules, inbox clean ([#25](https://github.com/tiagocolombo/hallmark/pull/25))
- Adopt open PRs: reopen shipped items for rebases and conflict fixes ([#20](https://github.com/tiagocolombo/hallmark/pull/20))
- hall update: install the latest hall from main ([#23](https://github.com/tiagocolombo/hallmark/pull/23))
- Your office: read and act on every entry; the Library never waits for you ([#19](https://github.com/tiagocolombo/hallmark/pull/19))
- Keep the Library local: learnings live with the journal, never in the repo ([#15](https://github.com/tiagocolombo/hallmark/pull/15))
- Override a budget hold without changing the budget ([#14](https://github.com/tiagocolombo/hallmark/pull/14))
- Budgets weigh tokens by price; hall continue moves an item on ([#13](https://github.com/tiagocolombo/hallmark/pull/13))
- Run each phase in parallel, with configurable slots ([#9](https://github.com/tiagocolombo/hallmark/pull/9))
- what each item is doing now, and what waits for you ([#11](https://github.com/tiagocolombo/hallmark/pull/11))
- Watch shipped PRs' CI; stack follow-ups on open PRs ([#6](https://github.com/tiagocolombo/hallmark/pull/6))
- Each repo runs on its own schedule in the daemon ([#5](https://github.com/tiagocolombo/hallmark/pull/5))
- Migrate from dev to rig
- README, DESIGN.md and the Stage 2 end-to-end run
- workstream E, the Library
- workstream H, intake, parallel parts and follow-ups
- workstream D, budgets, resume and notifications
- *(tui)* drive the app without a terminal and snapshot every view; ADR 0022
- *(library)* search, briefing, librarian, review and retirement; librarian prompt and schema
- *(assayer)* checks, reviews, verdicts and failures with the fake runner
- daemon passes, pauses, watchman and start/stop/status; ADR 0017
- ADR 0024 and the skill's parallel parts flow
- configure dist releases for macOS, Linux and Windows
- add the interactive design page and explain how Hallmark works
- README, condensed design, ADRs and contributor commands
- fmt, clippy and a test matrix on macOS, Linux and Windows
- drive hall against temporary git repos, hooks with captured inputs, insta snapshots
- record Step 0 spikes with real claude -p and hook samples
- set up the Nix dev shell for Rust

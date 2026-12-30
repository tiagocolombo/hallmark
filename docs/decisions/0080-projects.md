# 0080. Projects: a registry hall can create, add or clone

Status: Accepted, 2026-11-28. Amends 0037. Amended by 0109, and by 0102: an added
repository starts on Autopilot too. Part of the 0.4 plan
([docs/plans/v0.4.md](../plans/v0.4.md), section 5).

## Context

Hallmark starts with `cd repo && hall setup`, which assumes a git repository
and a person who knows what one is. Someone with an idea and no code has
nowhere to start. `repos.json` lists the repositories the daemon serves, but
nothing creates one. Fixed templates would make a non-developer pick a stack
they can't judge, and templates age quickly.

## Decision

A **project** is a registered folder that hall can create, add or clone.
Git always runs underneath, and a remote is optional.

- **The registry.** `repos.json` becomes the project registry: name, path,
  target (`local` or `github`), blueprint, and whether it was created or
  added. Existing entries migrate as added projects.
- **Commands:**
  - `hall project new <name> [--path] [--blueprint] [--github private|public]`
  - `hall project add <path> | --clone <owner/repo>`
  - `hall project list|remove|rename`

  `new` and `add` take `--autopilot manual|assisted|autopilot` and
  `--memory local|repo`. The defaults are Assisted for an added repository,
  Autopilot for a new project, and local memory. Commands never prompt (ADR
  0002); only the web app asks these as questions.
- **A new folder** gets `git init` with a local fallback identity, or the
  GitHub noreply address, then `hall init` and a brief. The projects root is
  `~/hallmark` (`projects.root`). The web app creates folders only there, or
  in a folder the person picked.
- **No templates: a foundation item.** A new project starts empty with its
  brief, and the Lead's first item is a foundation. The Architect picks the
  stack from the brief and writes a design note, which hall commits (ADR
  0078: read roles never write). The Builder then scaffolds the stack with
  its own generator and sets the gates and the preview (ADR 0084). A stack
  named in the brief wins.
- **Blueprints** are optional guard rails for the stack choice: a short
  profile per kind of product that names the preferred stacks, the gates
  they need, and the package registries the sandbox must reach. 0.4.0 ships
  `web-app`, and 0.4.x adds `api` and `static-site`. With no blueprint, the
  foundation item first asks a product question with two or three stack
  options, explained in plain words.
- **`.hallmark/` is the project's committed specialisation:** skills per
  role (ADR 0037), role overrides, blueprints, saved views, automations and
  the preview definition. They are read from the base branch, and changing
  them is an issue like any other, reviewed before it counts, so a branch
  can never rewrite its own review.
- `NOT_A_REPO` and `NOT_INITIALIZED` point to `hall project new` and `hall
  project add`. A new error, `PROJECT_NOT_FOUND`, covers a name or path
  that isn't registered.

## Consequences

- A non-developer starts from an idea. The factory picks and scaffolds the
  stack, and the person only answers product questions.
- The foundation item is the riskiest step: scaffolding inside a sandbox
  needs registries, toolchain installs and caches. M0 spikes it in every
  harness before anything depends on it. Spike S1 (docs/spikes.md), on
  Claude, found three conditions:
  - blueprints name the network domains **and** the cache paths their
    tools need;
  - toolchains under the home directory must be executable in the sandbox,
    which hall's read block prevented (fixed since by ADR 0088);
  - the work order scaffolds into a subdirectory, because the harness's own
    files keep the working directory from ever being empty.

  With those three handled, a Sonnet Builder scaffolded and verified a Vite
  app in 30 seconds for $0.26.
- `.hallmark/` turns the factory's behaviour into reviewed code, so it can
  improve itself without editing itself live.
- Existing repositories keep working as added projects, with target
  `github` and autopilot Assisted.

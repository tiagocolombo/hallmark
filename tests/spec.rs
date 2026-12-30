//! Integration tests for built-in zero-JVM TLA+ checking (`hall spec`),
//! JSONL trace conformance, anti-vacuity mutation proofs, and locked
//! contracts (ADR 0097).

use std::fs;
use std::path::Path;

use assert_cmd::Command;
use serde_json::Value;

use hallmark::config::{
    CaptureMode, Config, ContractApproval, MergeMode, SpecMode, render_initial,
};
use hallmark::item::State;
use hallmark::shipper::risk_line_for;
use hallmark::state::{self, Action};

use crate::common::{Env, commit_file, git};

fn hall(dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("hall").expect("hall binary");
    cmd.current_dir(dir).env("HALL_NO_HOOKS", "1");
    cmd
}

#[test]
fn hall_spec_checks_hallmarks_own_tla_spec_and_mutation() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));

    // 1. `hall spec list` discovers HallmarkLoop, its invariants, liveness, and .neg.cfg
    let out = hall(root)
        .args(["spec", "list", "--json"])
        .output()
        .expect("run hall spec list");
    assert!(
        out.status.success(),
        "list failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let list: Value = serde_json::from_slice(&out.stdout).expect("valid json");
    let specs = list["specs"].as_array().expect("specs array");
    let hl = specs
        .iter()
        .find(|s| s["name"] == "HallmarkLoop")
        .expect("HallmarkLoop discovered");
    assert!(
        hl["invariants"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "NoDoubleShip")
    );
    assert!(
        hl["properties"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "EventuallyTerminates")
    );
    assert_eq!(hl["neg_cfgs"].as_array().unwrap().len(), 1);

    // 2. `hall spec check` verifies safety + liveness + coverage + .neg.cfg mutation
    let out = hall(root)
        .args(["spec", "check", "--json"])
        .output()
        .expect("run hall spec check");
    assert!(
        out.status.success(),
        "spec check failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).expect("valid json");
    assert_eq!(v["passed"], true);
    assert_eq!(v["runner"], "builtin");
    let named = |list: &str, name: &str| {
        let all = v[list].as_array().unwrap();
        let found = all.iter().find(|x| x["name"] == name);
        found
            .unwrap_or_else(|| panic!("no {name} in {all:?}"))
            .clone()
    };
    // Each spec holds, and its anti-vacuity mutation ran and was caught.
    for (spec, mutations) in [
        ("HallmarkLoop", vec![("neg", "HallmarkMatchesHead")]),
        (
            "FailoverClaim",
            vec![
                ("neg", "FallbackHoldsItsClaim"),
                ("neg.holder", "FallbackHoldsItsClaim"),
                ("neg.release", "EndsOnlyItsClaim"),
                ("neg.unlocked", "OnlyTheLatestClaim"),
            ],
        ),
    ] {
        let check = named("checks", spec);
        assert_eq!(check["passed"], true);
        assert_eq!(check["status"], "ok");
        assert!(check["generated"].as_u64().unwrap() > 100);
        for (mutation, caught) in mutations {
            let mut_res = named("mutations", &format!("{spec}.{mutation}"));
            assert_eq!(mut_res["passed"], true);
            assert_eq!(mut_res["caught"], caught, "{mutation}");
        }
    }
}

#[test]
fn hall_spec_catches_invariant_violation_with_condensed_trace() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join("Broken.tla"),
        r#"---- MODULE Broken ----
EXTENDS Naturals
VARIABLE x
Init == x = 0
Step == x < 3 /\ x' = x + 1
Next == Step \/ (x = 3 /\ UNCHANGED x)
Inv == x < 2
====
"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join("Broken.cfg"),
        "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    )
    .unwrap();

    let out = hall(tmp.path())
        .args(["spec", "check", "Broken.tla", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(6));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["passed"], false);
    assert_eq!(v["checks"][0]["status"], "invariant");
    assert_eq!(v["checks"][0]["violated"], "Inv");
    let trace = v["checks"][0]["trace"].as_array().unwrap();
    assert_eq!(trace.len(), 3);
    assert_eq!(trace[2]["changes"]["x"], "2");
}

#[test]
fn hall_spec_fails_on_unreachable_dead_action() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join("Dead.tla"),
        r#"---- MODULE Dead ----
EXTENDS Naturals
VARIABLE x
Init == x = 0
Alive == x < 2 /\ x' = x + 1
Unreachable == x = 99 /\ x' = 100
Done == x = 2 /\ UNCHANGED x
Next == Alive \/ Unreachable \/ Done
Inv == x <= 2
====
"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join("Dead.cfg"),
        "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    )
    .unwrap();

    let out = hall(tmp.path())
        .args(["spec", "check", "Dead.tla", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(6));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["passed"], false);
    assert_eq!(v["checks"][0]["status"], "dead_action");
    let dead = v["checks"][0]["dead_actions"].as_array().unwrap();
    assert!(
        dead.iter()
            .any(|d| d.as_str().unwrap().contains("Unreachable"))
    );

    // With --no-coverage it passes
    let out = hall(tmp.path())
        .args(["spec", "check", "Dead.tla", "--no-coverage", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
}

#[test]
fn hall_spec_verify_neg_rejects_vacuous_mutation() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join("Vacuous.tla"),
        r#"---- MODULE Vacuous ----
EXTENDS Naturals
VARIABLE x
Init == x = 0
Step == x < 2 /\ x' = x + 1
Done == x = 2 /\ UNCHANGED x
Next == Step \/ Done
AlwaysTrue == x >= 0
====
"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join("Vacuous.neg.cfg"),
        "INIT Init\nNEXT Next\nINVARIANT AlwaysTrue\n",
    )
    .unwrap();

    let out = hall(tmp.path())
        .args([
            "spec",
            "verify-neg",
            "Vacuous.tla",
            "--config",
            "Vacuous.neg.cfg",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(6));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["passed"], false);
    assert!(v["message"].as_str().unwrap().contains("vacuous"));
}

#[test]
fn hall_spec_conform_validates_real_hallmark_state_machine_trace() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let tmp = tempfile::tempdir().unwrap();

    // Drive Hallmark's actual state machine (src/state.rs) and record observations
    let mut cur = State::Development;
    let mut lines =
        vec![r#"{"state":{"state":"Development","round":0,"sha":1,"hallmarkSha":0}}"#.to_string()];

    let transitions = [
        (
            Action::Ready,
            r#"{"action":"Ready","state":{"state":"Checks","round":1,"sha":1}}"#,
        ),
        (
            Action::ChecksPass,
            r#"{"state":{"state":"Review","round":1,"sha":1}}"#,
        ),
        (
            Action::Approve,
            r#"{"state":{"state":"Hallmarked","hallmarkSha":1}}"#,
        ),
        (
            Action::Ship,
            r#"{"state":{"state":"Closed","shippedCount":1,"shippedSha":1}}"#,
        ),
    ];
    for (act, obs) in transitions {
        cur = state::next(cur, act).expect("valid state transition");
        lines.push(obs.to_string());
    }
    // Invariant `EventuallyTerminates`: valid transitions reach terminal Closed state.
    assert_eq!(cur, State::Closed);

    let good_trace = tmp.path().join("good.jsonl");
    fs::write(&good_trace, lines.join("\n") + "\n").unwrap();

    // Validate real execution trace against specs/HallmarkLoop.tla with -hidden 2
    // (allowing internal Claim lease steps between state transitions)
    let out = hall(root)
        .args([
            "spec",
            "conform",
            "specs/HallmarkLoop.tla",
            "--trace",
            good_trace.to_str().unwrap(),
            "--hidden",
            "2",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "valid trace failed: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["passed"], true);
    assert_eq!(v["status"], "conforms");

    // Corrupted trace: skips Review and ships without hallmarkSha
    let bad_trace = tmp.path().join("bad.jsonl");
    fs::write(
        &bad_trace,
        concat!(
            "{\"state\":{\"state\":\"Development\",\"round\":0,\"sha\":1,\"hallmarkSha\":0}}\n",
            "{\"action\":\"Ready\",\"state\":{\"state\":\"Checks\",\"round\":1,\"sha\":1}}\n",
            "{\"state\":{\"state\":\"Closed\",\"shippedCount\":1,\"shippedSha\":1,\"hallmarkSha\":0}}\n",
        ),
    )
    .unwrap();
    let out = hall(root)
        .args([
            "spec",
            "conform",
            "specs/HallmarkLoop.tla",
            "--trace",
            bad_trace.to_str().unwrap(),
            "--hidden",
            "4",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(6));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["passed"], false);
    assert_eq!(v["status"], "mismatch");
    assert_eq!(v["line"], 3);
}

#[test]
fn locked_contracts_are_never_free_and_elevate_merge_risk() {
    let mut cfg = Config::default();
    assert!(!cfg.is_free("specs/HallmarkLoop.tla"));
    assert!(!cfg.is_free("specs/README.md"));
    assert!(!cfg.is_free("tests/e2e/checkout.spec.ts"));
    assert!(cfg.is_free("docs/notes.md"));

    // With merger auto, touching a locked spec requires 1 human approval by default
    cfg.merge.mode = MergeMode::Auto;
    let files = vec![
        "specs/HallmarkLoop.tla".to_string(),
        "src/lease.rs".to_string(),
    ];
    let (needed, _tiered, locked) = cfg.effective_approvals_needed(&files);
    assert_eq!(needed, 1);
    assert_eq!(locked, vec!["specs/HallmarkLoop.tla"]);
    let risk = risk_line_for(&cfg, &files, None);
    assert!(risk.contains("Needs 1 approval from people"), "{risk}");
    assert!(
        risk.contains("`specs/HallmarkLoop.tla` (`[contracts] locked`)"),
        "{risk}"
    );

    // With require_approval = lit, it becomes a lit path
    cfg.contracts.require_approval = ContractApproval::Lit;
    assert_eq!(cfg.merge_lit_paths(&files), vec!["specs/HallmarkLoop.tla"]);
    let risk = risk_line_for(&cfg, &files, None);
    assert!(risk.starts_with("A person merges it:"), "{risk}");
}

#[test]
fn detect_adds_hall_spec_check_when_specs_exist() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("Cargo.toml"), "[package]").unwrap();
    assert!(!hallmark::detect::gates(tmp.path()).contains(&"hall spec check".to_string()));

    fs::create_dir_all(tmp.path().join("specs")).unwrap();
    fs::write(
        tmp.path().join("specs/Proto.tla"),
        "---- MODULE Proto ----\n====",
    )
    .unwrap();
    assert!(hallmark::detect::gates(tmp.path()).contains(&"hall spec check".to_string()));
}

#[test]
fn hall_spec_check_runs_companion_traces_and_handles_flags_and_errors() {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("specs/traces")).unwrap();
    fs::write(
        tmp.path().join("specs/Counter.tla"),
        r#"---- MODULE Counter ----
EXTENDS Naturals
CONSTANT Limit
VARIABLE x
Init == x = 0
Step == x < Limit /\ x' = x + 1
Done == x = Limit /\ UNCHANGED x
Next == Step \/ Done
Inv == x <= 2
====
"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join("specs/Counter.cfg"),
        "INIT Init\nNEXT Next\nCONSTANT Limit = 2\nINVARIANT Inv\n",
    )
    .unwrap();
    fs::write(
        tmp.path().join("specs/Counter.neg.cfg"),
        "INIT Init\nNEXT Next\nCONSTANT Limit = 3\nINVARIANT Inv\n",
    )
    .unwrap();
    // Failing companion trace (jumps straight from 0 to 2 in one step)
    fs::write(
        tmp.path().join("specs/traces/Counter.jsonl"),
        "{\"state\":{\"x\":0}}\n{\"state\":{\"x\":2}}\n",
    )
    .unwrap();

    // 1. Directory check runs trace and fails (exit 6)
    let out = hall(tmp.path())
        .args(["spec", "check", "specs", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(6));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["passed"], false);
    assert_eq!(v["traces"][0]["passed"], false);

    // 2. Single-file check with --no-mutations STILL runs companion traces (F2)
    let out = hall(tmp.path())
        .args([
            "spec",
            "check",
            "specs/Counter.tla",
            "--no-mutations",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(6));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["passed"], false);
    assert!(v.get("mutations").is_none());
    assert_eq!(v["traces"][0]["passed"], false);

    // 3. Single-file check with --no-traces skips traces and passes
    let out = hall(tmp.path())
        .args([
            "spec",
            "check",
            "specs/Counter.tla",
            "--no-traces",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());

    // 4. Replace with valid trace -> directory check passes with trace conforms
    fs::write(
        tmp.path().join("specs/traces/Counter.jsonl"),
        "{\"state\":{\"x\":0}}\n{\"action\":\"Step\",\"state\":{\"x\":1}}\n{\"action\":\"Step\",\"state\":{\"x\":2}}\n",
    )
    .unwrap();
    let out = hall(tmp.path())
        .args(["spec", "check", "specs", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["traces"][0]["passed"], true);
    assert_eq!(v["traces"][0]["status"], "conforms");

    // 5. Missing .tla or missing .cfg -> exit 2 (USAGE)
    let out = hall(tmp.path())
        .args(["spec", "check", "specs/Missing.tla", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));

    fs::write(
        tmp.path().join("specs/NoCfg.tla"),
        "---- MODULE NoCfg ----\n====",
    )
    .unwrap();
    let out = hall(tmp.path())
        .args(["spec", "check", "specs/NoCfg.tla", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

/// A `PATH` that keeps `git` runnable in place (preserving sibling DLLs and
/// shims on Windows) while removing any directory that contains `tlx`.
fn path_without_tlx() -> std::ffi::OsString {
    let cur = std::env::var_os("PATH").unwrap_or_default();
    let kept: Vec<_> = std::env::split_paths(&cur)
        .filter(|dir| !dir.join("tlx").is_file() && !dir.join("tlx.exe").is_file())
        .collect();
    std::env::join_paths(kept).unwrap_or_default()
}

#[test]
fn hall_spec_propagates_invalid_hallmark_toml_and_honors_runner() {
    let env = Env::initialized();
    fs::write(env.repo.join(".hallmark.toml"), "this is [not valid toml\n").unwrap();
    let out = hall(&env.repo)
        .args(["spec", "check", "--json"])
        .output()
        .unwrap();
    assert!(!out.status.success(), "invalid config must not exit 0");

    // Restore valid config with a missing external runner -> verify-neg uses it (F12)
    fs::write(
        env.repo.join(".hallmark.toml"),
        "base = \"main\"\n[specs]\nrunner = \"tlx\"\n",
    )
    .unwrap();
    fs::create_dir_all(env.repo.join("specs")).unwrap();
    fs::write(
        env.repo.join("specs/Tiny.tla"),
        "---- MODULE Tiny ----\nVARIABLE x\nInit == x = 0\nNext == x' = x\nInv == x = 0\n====\n",
    )
    .unwrap();
    fs::write(
        env.repo.join("specs/Tiny.neg.cfg"),
        "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    )
    .unwrap();
    let no_tlx = path_without_tlx();
    let out = hall(&env.repo)
        .env("PATH", &no_tlx)
        .args([
            "spec",
            "verify-neg",
            "specs/Tiny.tla",
            "--config",
            "specs/Tiny.neg.cfg",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        v["error"]["message"].as_str().unwrap().contains("tlx"),
        "{v}"
    );
}

#[test]
fn doctor_reports_builtin_specs_off_mode_and_missing_external_runner() {
    let env = Env::initialized();
    fs::create_dir_all(env.repo.join("specs")).unwrap();
    fs::write(
        env.repo.join("specs/S.tla"),
        "---- MODULE S ----\nVARIABLE x\nInit == x = 0\nNext == x' = x\n====\n",
    )
    .unwrap();
    fs::write(env.repo.join("specs/S.cfg"), "INIT Init\nNEXT Next\n").unwrap();

    // 1. Default builtin runner reports spec count
    let r = env.hall(&env.repo, &["doctor"]);
    let checks = r.json["checks"].as_array().unwrap();
    let spec_check = checks.iter().find(|c| c["name"] == "specs").unwrap();
    assert_eq!(spec_check["ok"], true);
    assert!(
        spec_check["detail"]
            .as_str()
            .unwrap()
            .contains("1 TLA+ spec in specs (built-in everystate, zero JVM)"),
        "{spec_check}"
    );

    // 2. specs.mode = "off" omits the specs check
    fs::write(
        env.repo.join(".hallmark.toml"),
        "base = \"main\"\n[specs]\nmode = \"off\"\n",
    )
    .unwrap();
    let r = env.hall(&env.repo, &["doctor"]);
    assert!(
        r.json["checks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["name"] != "specs")
    );

    // 3. External runner absent from PATH reports failure + builtin fix hint
    fs::write(
        env.repo.join(".hallmark.toml"),
        "base = \"main\"\n[specs]\nrunner = \"tlx\"\n",
    )
    .unwrap();
    let no_tlx = path_without_tlx();
    let out = env
        .cmd(&env.repo)
        .env("PATH", &no_tlx)
        .args(["--json", "doctor"])
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let spec_check = v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "specs")
        .unwrap();
    assert_eq!(spec_check["ok"], false);
    assert!(
        spec_check["fix"]
            .as_str()
            .unwrap()
            .contains("hall config set specs.runner builtin"),
        "{spec_check}"
    );
}

#[test]
fn reviewer_prompt_reads_baseline_specs_from_base_sha_and_honors_modes() {
    let env = Env::initialized();
    commit_file(
        &env.repo,
        "specs/Pay.tla",
        "---- MODULE Pay ----\nVARIABLE x\nInit == x = 0\nNext == x' = x\nNoDoubleCharge == x = 0\n====\n",
    );
    commit_file(
        &env.repo,
        "specs/Pay.cfg",
        "INIT Init\nNEXT Next\nINVARIANT NoDoubleCharge\n",
    );
    commit_file(
        &env.repo,
        "specs/Pay.neg.cfg",
        "INIT Init\nNEXT Next\nINVARIANT NoDoubleCharge\n",
    );
    commit_file(
        &env.repo,
        ".hallmark.toml",
        "base = \"main\"\n[specs]\nmode = \"auto\"\npaths = [\"src/billing/**\"]\n",
    );

    let (id_str, wt) = env.new_item("Touch billing");
    let id: hallmark::item::ItemId = id_str.parse().unwrap();
    commit_file(&wt, "src/billing/charge.rs", "pub fn charge() {}\n");
    commit_file(&wt, "specs/Pay.cfg", "INIT Init\nNEXT Next\n");
    let sha = git(&wt, &["rev-parse", "HEAD"]);

    // Tamper with working tree on main_root (simulating `hall adopt` in main checkout):
    // base.sha still has NoDoubleCharge, working tree deleted it!
    fs::write(env.repo.join("specs/Pay.cfg"), "INIT Init\nNEXT Next\n").unwrap();

    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    let item = repo.hall.load_item(id).unwrap();
    let events = repo.hall.read_item(id).unwrap();
    let rev = hallmark::assayer::prompt::prepare(&repo, &item, &events, &sha, None).unwrap();

    // Must read baseline invariant from base.sha, NOT the tampered working tree (F1)
    assert!(
        rev.prompt.contains("## Formal specs and locked contracts"),
        "{}",
        rev.prompt
    );
    assert!(rev.prompt.contains("NoDoubleCharge"), "{}", rev.prompt);
    assert!(rev.prompt.contains("1 mutation check(s)"), "{}", rev.prompt);
    assert!(
        rev.prompt.contains("Locked contract files modified"),
        "{}",
        rev.prompt
    );
    assert!(
        rev.prompt.contains("Protocol-critical paths changed"),
        "{}",
        rev.prompt
    );

    // effective_gates automatically adds `hall spec check` when specs exist at sha
    let eff = hallmark::assayer::checks::effective_gates(&repo, &sha);
    assert!(eff.iter().any(|g| g.cmd() == "hall spec check"), "{eff:?}");

    // Switch base config to specs.mode = "on" -> even an unrelated file gets spec audit (F3)
    commit_file(
        &env.repo,
        ".hallmark.toml",
        "base = \"main\"\n[specs]\nmode = \"on\"\n",
    );
    let (id2_str, wt2) = env.new_item("Ordinary change");
    let id2: hallmark::item::ItemId = id2_str.parse().unwrap();
    commit_file(&wt2, "src/ui.rs", "pub fn btn() {}\n");
    let sha2 = git(&wt2, &["rev-parse", "HEAD"]);
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    let item2 = repo.hall.load_item(id2).unwrap();
    let events2 = repo.hall.read_item(id2).unwrap();
    let rev2 = hallmark::assayer::prompt::prepare(&repo, &item2, &events2, &sha2, None).unwrap();
    assert!(
        rev2.prompt.contains("Formal spec mode is `on`"),
        "{}",
        rev2.prompt
    );

    // Switch base config to specs.mode = "off" -> touching tests/e2e still warns on
    // locked contracts, omits baseline TLA+ spec discovery, and effective_gates skips it
    commit_file(
        &env.repo,
        ".hallmark.toml",
        "base = \"main\"\n[specs]\nmode = \"off\"\n",
    );
    let (id3_str, wt3) = env.new_item("E2E edit");
    let id3: hallmark::item::ItemId = id3_str.parse().unwrap();
    commit_file(
        &wt3,
        "tests/e2e/login.spec.ts",
        "test('login', () => {});\n",
    );
    let sha3 = git(&wt3, &["rev-parse", "HEAD"]);
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    let item3 = repo.hall.load_item(id3).unwrap();
    let events3 = repo.hall.read_item(id3).unwrap();
    let rev3 = hallmark::assayer::prompt::prepare(&repo, &item3, &events3, &sha3, None).unwrap();
    assert!(
        rev3.prompt.contains("Locked contract files modified"),
        "{}",
        rev3.prompt
    );
    assert!(
        !rev3.prompt.contains("Baseline specs in"),
        "specs.mode = off must not scan specs: {}",
        rev3.prompt
    );
    let eff_off = hallmark::assayer::checks::effective_gates(&repo, &sha3);
    assert!(
        !eff_off.iter().any(|g| g.cmd() == "hall spec check"),
        "{eff_off:?}"
    );
}

#[test]
fn risk_line_labels_merge_tier_accurately_and_render_initial_includes_specs() {
    // F9: merge.one_approval + contracts.two_approvals keeps merge label as one_approval
    let mut cfg = Config::default();
    cfg.merge.mode = MergeMode::Auto;
    cfg.merge.one_approval = vec!["src/auth/**".into()];
    cfg.contracts.require_approval = ContractApproval::TwoApprovals;
    let files = vec!["src/auth/login.rs".into(), "specs/Auth.tla".into()];
    let risk = risk_line_for(&cfg, &files, None);
    assert!(risk.contains("Needs 2 approvals"), "{risk}");
    assert!(
        risk.contains("`src/auth/login.rs` (`[merge] one_approval`)"),
        "{risk}"
    );
    assert!(
        risk.contains("`specs/Auth.tla` (`[contracts] locked`)"),
        "{risk}"
    );

    // New setups (`render_initial`) include [specs] and [contracts] by default
    let initial = render_initial("main", &["cargo test".into()], CaptureMode::Gate);
    assert!(initial.contains("[specs]"), "{initial}");
    assert!(initial.contains("[contracts]"), "{initial}");
    let parsed = Config::parse(&initial).expect("initial toml parses");
    assert_eq!(parsed.specs.mode, SpecMode::Auto);
    assert_eq!(
        parsed.contracts.require_approval,
        ContractApproval::OneApproval
    );
}

#[test]
fn hall_spec_uses_config_conform_hidden_and_stutter_and_audits_invariants() {
    let env = Env::initialized();
    commit_file(
        &env.repo,
        "specs/Step.tla",
        r#"---- MODULE Step ----
(* Simple bounded counter protocol. *)
EXTENDS Naturals
VARIABLE x
Init == x = 0
Inc == x < 3 /\ x' = x + 1
Done == x = 3 /\ UNCHANGED x
Next == Inc \/ Done
TypeOK == x \in 0..3
\* Counter never exceeds three.
BoundedCounter == x <= 3
====
"#,
    );
    commit_file(
        &env.repo,
        "specs/Step.cfg",
        "INIT Init\nNEXT Next\nINVARIANTS\n  TypeOK\n  BoundedCounter\n",
    );
    // Sparse trace: skips x=1 (needs hidden>=1) and repeats x=2 (needs stutter=true)
    commit_file(
        &env.repo,
        "specs/traces/Step.jsonl",
        "{\"state\":{\"x\":0}}\n{\"state\":{\"x\":2}}\n{\"state\":{\"x\":2}}\n{\"state\":{\"x\":3}}\n",
    );

    // Default config (conform_hidden=0, conform_stutter=false): trace fails
    let r = env.hall(&env.repo, &["spec", "check", "--json"]);
    assert_eq!(r.code, 6, "{}", r.stdout);
    assert_eq!(r.json["traces"][0]["passed"], false);

    // Enable conform_hidden=2 and conform_stutter=true in .hallmark.toml:
    // both `hall spec check` and `hall spec conform` pick up config defaults!
    commit_file(
        &env.repo,
        ".hallmark.toml",
        "base = \"main\"\n[specs]\nconform_hidden = 2\nconform_stutter = true\n",
    );
    let r = env.hall(&env.repo, &["spec", "check", "--json"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["passed"], true);
    assert_eq!(r.json["traces"][0]["passed"], true);

    let r = env.hall(
        &env.repo,
        &[
            "spec",
            "conform",
            "specs/Step.tla",
            "--trace",
            "specs/traces/Step.jsonl",
            "--json",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["passed"], true);

    // CLI --hidden 0 overrides config conform_hidden = 2 and fails again
    let r = env.hall(&env.repo, &["spec", "check", "--hidden", "0", "--json"]);
    assert_eq!(r.code, 6, "{}", r.stdout);

    // Remove the trace so BoundedCounter is unmapped (mentioning it in docs/ must NOT count)
    fs::remove_file(env.repo.join("specs/traces/Step.jsonl")).unwrap();
    git(&env.repo, &["add", "-A"]);
    git(&env.repo, &["commit", "-m", "drop trace"]);
    commit_file(
        &env.repo,
        "docs/notes.md",
        "Mentions BoundedCounter in prose only.\n",
    );

    let r = env.hall(&env.repo, &["spec", "audit", "--json"]);
    assert_eq!(r.code, 6, "{}", r.stdout);
    assert_eq!(r.json["passed"], false);
    assert_eq!(r.json["unmapped"], 1);
    assert_eq!(r.json["mappings"][0]["name"], "BoundedCounter");

    // `hall spec audit` on a single `.tla` file also fails (exit 6) when unmapped (F3)
    let r = env.hall(&env.repo, &["spec", "audit", "specs/Step.tla", "--json"]);
    assert_eq!(r.code, 6, "{}", r.stdout);
    assert_eq!(r.json["unmapped"], 1);

    // `hall spec audit` on a nonexistent path fails with USAGE (exit 2), never false-green (F3)
    let r = env.hall(&env.repo, &["spec", "audit", "specs_missing", "--json"]);
    assert_eq!(r.code, 2, "{}", r.stdout);

    // Enable check_invariants = true -> `hall spec check` fails until mapped in code/tests
    commit_file(
        &env.repo,
        ".hallmark.toml",
        "base = \"main\"\n[specs]\ncheck_invariants = true\n",
    );
    let r = env.hall(&env.repo, &["spec", "check", "--json"]);
    assert_eq!(r.code, 6, "{}", r.stdout);
    assert_eq!(r.json["invariants"]["passed"], false);

    // --no-invariants skips audit even when check_invariants = true
    let r = env.hall(&env.repo, &["spec", "check", "--no-invariants", "--json"]);
    assert_eq!(r.code, 0, "{}", r.stdout);

    // Pin BoundedCounter in a test file -> `hall spec audit` (dir & file) and `hall spec check` pass!
    commit_file(
        &env.repo,
        "tests/counter.rs",
        "// Pins BoundedCounter invariant\nfn test_bounded() { assert!(3 <= 3); }\n",
    );
    let r = env.hall(&env.repo, &["spec", "audit", "--json"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["passed"], true);
    assert_eq!(r.json["mapped"], 1);
    assert!(
        r.json["mappings"][0]["references"][0]
            .as_str()
            .unwrap()
            .starts_with("tests/counter.rs:")
    );
    let r = env.hall(&env.repo, &["spec", "audit", "specs/Step.tla", "--json"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["passed"], true);

    let r = env.hall(&env.repo, &["spec", "check", "--json"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["invariants"]["passed"], true);

    // `hall spec explain` outputs deterministic plain-English summary + Mermaid
    let r = env.hall(&env.repo, &["spec", "explain", "--json"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let spec = &r.json["specs"][0];
    assert_eq!(spec["name"], "Step");
    assert_eq!(
        spec["invariants"][1]["description"],
        "Counter never exceeds three."
    );
    assert!(
        spec["mermaid"]
            .as_str()
            .unwrap()
            .starts_with("stateDiagram-v2")
    );
}

#[test]
fn hallmark_own_spec_passes_audit_and_explain() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = hall(root)
        .args(["spec", "audit", "--json"])
        .output()
        .expect("run hall spec audit");
    assert!(
        out.status.success(),
        "hall spec audit failed on hallmark repo: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["passed"], true);
    assert_eq!(v["unmapped"], 0);
    assert!(v["mapped"].as_u64().unwrap() >= 4);
    // Verify each safety invariant is pinned in real behavioral tests (tests/shipper.rs)
    let mappings = v["mappings"].as_array().unwrap();
    for inv in [
        "NoDoubleShip",
        "OnlyHallmarkedCommitShips",
        "HallmarkMatchesHead",
    ] {
        let m = mappings.iter().find(|x| x["name"] == inv).unwrap();
        let refs = m["references"].as_array().unwrap();
        assert!(
            refs.iter()
                .any(|r| r.as_str().unwrap().starts_with("tests/shipper.rs:")),
            "{inv} should be pinned in tests/shipper.rs: {refs:?}"
        );
    }

    let out = hall(root)
        .args(["spec", "explain", "--json"])
        .output()
        .expect("run hall spec explain");
    assert!(out.status.success());
    let ex: Value = serde_json::from_slice(&out.stdout).unwrap();
    let specs = ex["specs"].as_array().unwrap();
    let hl = specs.iter().find(|s| s["name"] == "HallmarkLoop").unwrap();
    assert!(
        hl["mermaid"]
            .as_str()
            .unwrap()
            .contains("Development --> Checks: Ready")
    );
}

#[test]
fn hall_verify_scaffolds_runs_and_injects_base_verify_skill() {
    let env = Env::initialized();

    // 1. Before setup: status shows no verify skill and verify_exec=false
    let r = env.hall(&env.repo, &["verify", "--status", "--json"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(r.json["skill_on_base"].is_null());
    assert_eq!(r.json["skill_in_worktree"], false);
    assert_eq!(r.json["verify_exec"], false);

    // 2. `hall verify --init` scaffolds `.hallmark/skills/verify/SKILL.md`
    let r = env.hall(&env.repo, &["verify", "--init", "--json"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["skill_in_worktree"], true);
    let skill_path = env.repo.join(".hallmark/skills/verify/SKILL.md");
    assert!(skill_path.is_file());
    let content = fs::read_to_string(&skill_path).unwrap();
    assert!(content.contains("name: verify"));

    // Repeating --init without --force fails with USAGE (exit 2)
    let r = env.hall(&env.repo, &["verify", "--init", "--json"]);
    assert_eq!(r.code, 2, "{}", r.stdout);

    // --init --force succeeds
    let r = env.hall(&env.repo, &["verify", "--init", "--force", "--json"]);
    assert_eq!(r.code, 0, "{}", r.stdout);

    // 3. Commit the verify skill to base -> status shows it active on base,
    // and SessionStart hook injects it from base (not from tampered working tree!)
    commit_file(
        &env.repo,
        ".hallmark/skills/verify/SKILL.md",
        "---\nname: verify\n---\n\nBASE_VERIFY_RECIPE_OK\n",
    );
    let r = env.hall(&env.repo, &["verify", "--status", "--json"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(
        r.json["skill_on_base"]
            .as_str()
            .unwrap()
            .contains("extends on main")
    );

    // Tamper on disk; SessionStart must still inject BASE_VERIFY_RECIPE_OK from base.sha
    fs::write(&skill_path, "TAMPERED_LOCAL_VERIFY_SKILL\n").unwrap();
    let hook_in = serde_json::json!({
        "session_id": "s-verify-1",
        "cwd": env.repo.to_string_lossy(),
        "source": "startup"
    });
    // `env.hook` clears HALL_NO_HOOKS, which the checks set for every gate.
    let r = env.hook("session-start", &hook_in);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let ctx = r.json["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(ctx.contains("BASE_VERIFY_RECIPE_OK"), "{ctx}");
    assert!(!ctx.contains("TAMPERED_LOCAL_VERIFY_SKILL"), "{ctx}");

    // 4. `verify_command` execution (pass and fail)
    let r = env.hall(&env.repo, &["verify", "--run", "--json"]);
    assert_eq!(r.code, 2, "should refuse when verify_command is empty");

    commit_file(
        &env.repo,
        ".hallmark.toml",
        "base = \"main\"\nverify_command = \"echo LIVE_OK\"\n",
    );
    let r = env.hall(&env.repo, &["verify", "--json"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["run"]["passed"], true);
    assert!(
        r.json["run"]["output"]
            .as_str()
            .unwrap()
            .contains("LIVE_OK")
    );

    commit_file(
        &env.repo,
        ".hallmark.toml",
        "base = \"main\"\nverify_command = \"echo LIVE_FAIL && exit 1\"\n",
    );
    let r = env.hall(&env.repo, &["verify", "--run", "--json"]);
    assert_eq!(r.code, 6, "{}", r.stdout);
    assert_eq!(r.json["run"]["passed"], false);

    // 5. `hall verify --run` from a subdirectory runs at worktree root (F9)
    let sub = env.repo.join("src/nested");
    fs::create_dir_all(&sub).unwrap();
    commit_file(&env.repo, "marker.txt", "ROOT_OK\n");
    let read_cmd = if cfg!(windows) {
        "type marker.txt"
    } else {
        "cat marker.txt"
    };
    commit_file(
        &env.repo,
        ".hallmark.toml",
        &format!("base = \"main\"\nverify_command = \"{read_cmd}\"\n"),
    );
    let r = env.hall(&sub, &["verify", "--run", "--json"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(
        r.json["run"]["output"]
            .as_str()
            .unwrap()
            .contains("ROOT_OK")
    );

    // 6. Headless assayer cannot run `hall verify --init` (F8)
    let out = Command::cargo_bin("hall")
        .unwrap()
        .current_dir(&env.repo)
        .env("HALL_NO_HOOKS", "1")
        .env("HALL_HEADLESS", "1")
        .env("HALL_ACTOR", "assayer")
        .args(["verify", "--init", "--force", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(5));
    let denied: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(denied["error"]["code"], "GATE_DENIED");

    // 7. Invalid --timeout returns USAGE (exit 2)
    let r = env.hall(
        &env.repo,
        &["verify", "--run", "--timeout", "notaduration", "--json"],
    );
    assert_eq!(r.code, 2, "{}", r.stdout);

    // 8. Timeout kills entire process tree (no hang on background child) (F2)
    #[cfg(unix)]
    {
        commit_file(
            &env.repo,
            ".hallmark.toml",
            "base = \"main\"\nverify_command = \"sleep 30 & wait\"\n",
        );
        let started = std::time::Instant::now();
        let r = env.hall(&env.repo, &["verify", "--run", "--timeout", "1s", "--json"]);
        assert_eq!(r.code, 6, "{}", r.stdout);
        assert_eq!(r.json["run"]["passed"], false);
        assert_eq!(r.json["run"]["timed_out"], true);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "verify --timeout hung for {:?}",
            started.elapsed()
        );
    }

    // 9. Stacked item worktree checks `item.base` for `.hallmark/skills/verify/SKILL.md` (F10)
    let env2 = Env::initialized();
    let (_, wt_parent) = env2.new_item("Parent with verify skill");
    commit_file(
        &wt_parent,
        ".hallmark/skills/verify/SKILL.md",
        "---\nname: verify\n---\nSTACKED_BASE_VERIFY\n",
    );
    let parent_branch = git(&wt_parent, &["rev-parse", "--abbrev-ref", "HEAD"]);
    commit_file(
        &env2.repo,
        ".hallmark.toml",
        &format!("base = \"{parent_branch}\"\n"),
    );
    let (_, child_wt) = env2.new_item("Child on parent");
    commit_file(&env2.repo, ".hallmark.toml", "base = \"main\"\n");
    let r = env2.hall(&child_wt, &["verify", "--status", "--json"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(
        r.json["skill_on_base"]
            .as_str()
            .is_some_and(|s| s.contains(&parent_branch)),
        "expected item.base ({parent_branch}), got: {}",
        r.stdout
    );
}

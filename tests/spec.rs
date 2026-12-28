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
    let check = &v["checks"][0];
    assert_eq!(check["name"], "HallmarkLoop");
    assert_eq!(check["passed"], true);
    assert_eq!(check["status"], "ok");
    assert!(check["generated"].as_u64().unwrap() > 100);
    // Anti-vacuity mutation automatically ran and caught HallmarkMatchesHead
    let mut_res = &v["mutations"][0];
    assert_eq!(mut_res["passed"], true);
    assert_eq!(mut_res["caught"], "HallmarkMatchesHead");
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

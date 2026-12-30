//! The integration tests, as one program: they compile and link once, and
//! every file's tests run side by side. `cargo test --test suite merger::`
//! runs one file's. `tui.rs` is a program of its own: it holds a daemon's
//! lock for as long as it runs.

mod c_support;
mod common;

mod accept;
#[cfg(unix)]
mod adopt;
mod architect;
mod assayer;
mod backlog;
mod bench;
mod brief;
mod builder;
#[cfg(unix)]
mod ci;
mod cli;
mod condense;
mod config;
mod r#continue;
mod daemon;
#[cfg(unix)]
mod delivery;
mod docs;
mod engines_harnesses;
mod eval;
mod extensions;
mod fixer;
mod foundation;
mod gazette;
mod hooks;
mod index_guard;
mod intake;
mod integrations;
mod introspect;
mod leftovers;
mod library;
mod local_ship;
mod login_service;
#[cfg(unix)]
mod merger;
mod parallel;
mod plan;
mod plan_apply;
mod plan_questions;
mod plan_slices;
mod planner_eval;
mod planning_cost;
mod project;
mod ps;
mod records;
mod run_stream;
mod self_healing;
mod setup;
mod shipper;
mod snapshots;
mod sources;
mod spec;
mod sweeper;
mod threads;
mod trace;
mod update;
mod usage_notify;
mod web;
mod welcome;
mod words;
#[cfg(unix)]
mod workflow;

/// Cargo doesn't look for test files itself any more (`autotests = false`):
/// one that is missing above would never run.
#[test]
fn every_test_file_is_in_a_program() {
    let suite = include_str!("suite.rs");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    for e in std::fs::read_dir(dir).unwrap() {
        let name = e.unwrap().file_name().to_string_lossy().to_string();
        let Some(name) = name.strip_suffix(".rs") else {
            continue;
        };
        if ["suite", "tui"].contains(&name) {
            continue;
        }
        let listed = suite
            .lines()
            .any(|l| l == format!("mod {name};") || l == format!("mod r#{name};"));
        assert!(listed, "add `mod {name};` to tests/suite.rs");
    }
}

/// The sharded jobs name each test program: one they leave out
/// would never run there.
#[test]
fn every_test_program_runs_on_windows() {
    check_test_programs("windows");
}

#[test]
fn every_test_program_runs_on_macos() {
    check_test_programs("macos");
}

fn check_test_programs(os: &str) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let ci = std::fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap();
    let parts = ci.split_once(&format!("\n  {os}-parts:")).unwrap().1;
    let parts = parts.split_once(&format!("\n  {os}:")).unwrap().0;
    let words: Vec<&str> = parts.split_whitespace().collect();
    let manifest: toml::Value = toml::from_str(&manifest).unwrap();
    for t in manifest["test"].as_array().unwrap() {
        let name = t["name"].as_str().unwrap();
        assert!(
            words.windows(2).any(|w| w == ["--test", name]),
            "add `--test {name}` to {os}-parts in ci.yml"
        );
    }
}

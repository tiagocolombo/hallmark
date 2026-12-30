//! Hallmark: a local, agent-first development loop for any git repository.
//!
//! The binary is `hall`. Agents are its main users, so every command
//! follows one contract (see `output.rs` and `error.rs`): JSON when stdout
//! isn't a terminal, a `next` list in every reply, errors as data with
//! documented exit codes.

pub mod architect;
pub mod assayer;
pub mod autopilot;
pub mod backlog;
pub mod bench;
pub mod board;
pub mod budget;
pub mod builder;
pub mod ci;
pub mod cli;
pub mod commands;
pub mod condense;
pub mod config;
pub mod conventional;
pub mod daemon;
pub mod delivery;
pub mod detect;
pub mod engine;
pub mod error;
pub mod event;
pub mod extensions;
pub mod findings;
pub mod fixer;
pub mod gate;
pub mod gazette;
pub mod gh;
pub mod git;
pub mod git_hooks;
pub mod harness;
pub mod hooks;
pub mod index;
pub mod instances;
pub mod intake;
pub mod integrations;
pub mod item;
pub mod journal;
pub mod lease;
pub mod leftovers;
pub mod library;
pub mod mcp;
pub mod merger;
pub mod notify;
pub mod now;
pub mod output;
pub mod paths;
pub mod planner_eval;
pub mod plans;
pub mod plugin;
pub mod process;
pub mod recovery;
pub mod replan;
pub mod repo;
pub mod resume;
pub mod reverts;
pub mod runner;
pub mod settings;
pub mod shipper;
pub mod skills;
pub mod slices;
pub mod spec;
pub mod stamp;
pub mod state;
pub mod sweeper;
pub mod threads;
pub mod trace;
pub mod tui;
pub mod usage;
pub mod watchman;
pub mod web;
pub mod words;
pub mod worker;

pub use cli::run;

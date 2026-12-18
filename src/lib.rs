//! audit-agent: a Rust QA, bug and audit agent.
//!
//! Deterministic checks first (cargo gates, static Rust scans, non-Rust logic detection,
//! secrets/privacy, license and links, git/CI hygiene, docs and taste heuristics, stack
//! contracts), then an optional free-LLM taste review.

pub mod checks;
pub mod engine;
pub mod model;
pub mod report;
pub mod stack;
pub mod taste;
pub mod util;

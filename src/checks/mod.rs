//! Deterministic check modules. Every check is pure observation: it never edits the
//! repo except the opt-in `cargo fmt` under `--fix-safe`.

pub mod build;
pub mod docs;
pub mod git;
pub mod license;
pub mod nonrust;
pub mod secrets;

/// Category names accepted by `--category`.
pub const REPO_CATEGORIES: &[&str] = &["build", "nonrust", "secrets", "license", "git", "docs", "taste"];

//! Shared data model: severities, findings, category cards, repo report cards.

use crate::policy;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Finding severity. Blockers and majors fail a category by default; minors and info
/// only lower the score or inform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Blocker,
    Major,
    Minor,
    Info,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Blocker => "blocker",
            Severity::Major => "major",
            Severity::Minor => "minor",
            Severity::Info => "info",
        }
    }

    /// The twin's view of this severity; the decision lives in `policy`.
    fn twin(self) -> policy::Sev {
        match self {
            Severity::Blocker => policy::Sev::Blocker,
            Severity::Major => policy::Sev::Major,
            Severity::Minor => policy::Sev::Minor,
            Severity::Info => policy::Sev::Info,
        }
    }

    /// Points removed from the 100-point repo score.
    pub fn penalty(self) -> i32 {
        self.twin().penalty()
    }

    /// Does this severity fail its category? `major_warn` downgrades majors to warnings.
    pub fn fails(self, major_warn: bool) -> bool {
        self.twin().fails(major_warn)
    }

    /// Map an LLM-provided severity string onto the model. Never returns Blocker:
    /// the optional taste review is advisory.
    pub fn from_llm(s: &str) -> Severity {
        match policy::Sev::from_llm(s) {
            policy::Sev::Blocker => Severity::Blocker,
            policy::Sev::Major => Severity::Major,
            policy::Sev::Minor => Severity::Minor,
            policy::Sev::Info => Severity::Info,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pass,
    Fail,
    Skip,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Pass => "PASS",
            Status::Fail => "FAIL",
            Status::Skip => "SKIP",
        }
    }
}

/// One audit finding: what is wrong, where, how bad, and the one-line fix.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    pub code: String,
    pub severity: Severity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    pub message: String,
    pub fix: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

impl Finding {
    pub fn new(code: &str, severity: Severity, message: impl Into<String>, fix: impl Into<String>) -> Self {
        Finding {
            code: code.to_string(),
            severity,
            file: None,
            line: None,
            message: message.into(),
            fix: fix.into(),
            detail: None,
            category: None,
        }
    }

    pub fn at(mut self, file: impl Into<String>, line: Option<u32>) -> Self {
        self.file = Some(file.into());
        self.line = line;
        self
    }

    pub fn at_opt(mut self, file: Option<String>, line: Option<u32>) -> Self {
        if file.is_some() {
            self.file = file;
        }
        if line.is_some() {
            self.line = line;
        }
        self
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        let d = detail.into();
        if !d.trim().is_empty() {
            self.detail = Some(d);
        }
        self
    }

    /// `file:line` (or just the file, or "-").
    pub fn loc(&self) -> String {
        match (&self.file, self.line) {
            (Some(f), Some(l)) => format!("{f}:{l}"),
            (Some(f), None) => f.clone(),
            _ => "-".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Counts {
    pub blocker: usize,
    pub major: usize,
    pub minor: usize,
    pub info: usize,
}

impl Counts {
    pub fn tally(findings: &[Finding]) -> Counts {
        let mut c = Counts::default();
        for f in findings {
            match f.severity {
                Severity::Blocker => c.blocker += 1,
                Severity::Major => c.major += 1,
                Severity::Minor => c.minor += 1,
                Severity::Info => c.info += 1,
            }
        }
        c
    }
}

/// Result of one check category for one repo.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryReport {
    pub name: String,
    pub status: Status,
    pub summary: String,
    pub findings: Vec<Finding>,
}

impl CategoryReport {
    pub fn skip(name: &str, reason: &str) -> Self {
        CategoryReport {
            name: name.to_string(),
            status: Status::Skip,
            summary: reason.to_string(),
            findings: Vec::new(),
        }
    }

    /// Build a category card. Findings are tagged with the category, sorted by severity,
    /// and the status is FAIL when any finding fails under `major_warn`.
    pub fn from_findings(name: &str, mut findings: Vec<Finding>, major_warn: bool, ok_summary: &str) -> Self {
        for f in &mut findings {
            f.category = Some(name.to_string());
        }
        findings.sort_by(|a, b| {
            a.severity
                .cmp(&b.severity)
                .then_with(|| a.file.cmp(&b.file))
                .then_with(|| a.line.cmp(&b.line))
                .then_with(|| a.code.cmp(&b.code))
        });
        let sevs: Vec<policy::Sev> = findings.iter().map(|f| f.severity.twin()).collect();
        let decided = policy::category(major_warn, ok_summary, &sevs);
        let status = if decided.status == "fail" { Status::Fail } else { Status::Pass };
        CategoryReport { name: name.to_string(), status, summary: decided.summary, findings }
    }
}

/// Scorecard for one repo (or the stack): 0-100, PASS/FAIL, one card per category.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoReport {
    pub name: String,
    pub path: String,
    pub kind: String,
    pub score: u32,
    pub passed: bool,
    pub categories: Vec<CategoryReport>,
    pub counts: Counts,
    pub notes: Vec<String>,
}

impl RepoReport {
    pub fn finalize(&mut self, _major_warn: bool) {
        let cats: Vec<policy::Cat> = self
            .categories
            .iter()
            .map(|cat| policy::Cat {
                failed: cat.status == Status::Fail,
                sevs: cat.findings.iter().map(|f| f.severity.twin()).collect(),
            })
            .collect();
        let decided = policy::finalize(&cats);
        self.counts =
            Counts { blocker: decided.blocker, major: decided.major, minor: decided.minor, info: decided.info };
        self.score = decided.score;
        self.passed = decided.passed;
    }

    pub fn finding_count(&self) -> usize {
        self.categories.iter().map(|c| c.findings.len()).sum()
    }
}

/// Run configuration shared by every check.
#[derive(Debug, Clone)]
pub struct Config {
    /// Skip the cargo gates (fmt, clippy, test, doc, release build).
    pub fast: bool,
    /// Apply the only safe autofix: `cargo fmt --all` where the format gate fails.
    pub fix_safe: bool,
    /// Treat majors as warnings instead of failures.
    pub major_warn: bool,
    /// Run the optional free-LLM taste review.
    pub llm: bool,
    /// Per-command timeout for cargo gates and CLI probes.
    pub timeout_secs: u64,
    /// Parallel workers for `scan`.
    pub jobs: usize,
    /// Restrict to these category names (None = all).
    pub categories: Option<Vec<String>>,
}

impl Config {
    pub fn new() -> Self {
        Config {
            fast: false,
            fix_safe: false,
            major_warn: false,
            llm: false,
            timeout_secs: 300,
            jobs: 4,
            categories: None,
        }
    }

    pub fn wants(&self, category: &str) -> bool {
        match &self.categories {
            None => true,
            Some(v) => v.iter().any(|c| c == category),
        }
    }

    pub fn timeout(&self) -> Duration {
        Duration::from_secs(self.timeout_secs.max(1))
    }
}

impl Default for Config {
    fn default() -> Self {
        Config::new()
    }
}

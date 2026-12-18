//! Rendering: terminal report cards + summary table, markdown report, JSON.

use crate::model::*;
use crate::util::unix_now;
use serde_json::json;

/// Three-letter code for a category, used in the summary table.
pub fn category_code(name: &str) -> &'static str {
    match name {
        "build" => "BLD",
        "nonrust" => "NRS",
        "secrets" => "SEC",
        "license" => "LIC",
        "git" => "GIT",
        "docs" => "DOC",
        "taste" => "TST",
        "stack" => "STK",
        _ => "???",
    }
}

const TABLE_CODES: &[&str] = &["BLD", "NRS", "SEC", "LIC", "GIT", "DOC", "TST", "STK"];

fn trunc_plain(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else if max <= 3 {
        s.chars().take(max).collect()
    } else {
        let mut t: String = s.chars().take(max - 3).collect();
        t.push_str("...");
        t
    }
}

fn finding_lines(report: &RepoReport) -> Vec<&Finding> {
    let mut v: Vec<&Finding> = report.categories.iter().flat_map(|c| c.findings.iter()).collect();
    v.sort_by(|a, b| {
        a.severity
            .cmp(&b.severity)
            .then_with(|| a.category.cmp(&b.category))
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.line.cmp(&b.line))
    });
    v
}

/// Compact per-repo summary table (one row per report).
pub fn summary_table(reports: &[RepoReport]) -> String {
    let cols: Vec<&str> = TABLE_CODES
        .iter()
        .copied()
        .filter(|code| reports.iter().any(|r| r.categories.iter().any(|c| category_code(&c.name) == *code)))
        .collect();
    let mut out = String::new();
    out.push_str(&format!("{:<32} {:>5}  ", "REPO", "SCORE"));
    for c in &cols {
        out.push_str(&format!("{c:<5}"));
    }
    out.push_str("  VERDICT\n");
    for r in reports {
        out.push_str(&format!("{:<32} {:>5}  ", trunc_plain(&r.name, 32), format!("{}/100", r.score)));
        for code in &cols {
            let cell = match r.categories.iter().find(|c| category_code(&c.name) == *code) {
                Some(c) => match c.status {
                    Status::Pass => "PASS",
                    Status::Fail => "FAIL",
                    Status::Skip => "-",
                },
                None => " ",
            };
            out.push_str(&format!("{cell:<5}"));
        }
        out.push_str(&format!("  {}", if r.passed { "PASS" } else { "FAIL" }));
        if !r.passed {
            out.push_str(&format!("  ({} blocker, {} major)", r.counts.blocker, r.counts.major));
        }
        out.push('\n');
    }
    out
}

/// Full terminal report: per-repo cards with findings, then the summary table.
pub fn human_report(reports: &[RepoReport], title: &str) -> String {
    let mut s = String::new();
    let passed = reports.iter().filter(|r| r.passed).count();
    s.push_str(&format!("audit-agent {} - {title}\n", env!("CARGO_PKG_VERSION")));
    s.push_str(&format!("targets: {}   passed: {}   failed: {}\n\n", reports.len(), passed, reports.len() - passed));
    for r in reports {
        s.push_str(&format!("== {}   {}   {}/100\n", r.name, if r.passed { "PASS" } else { "FAIL" }, r.score));
        s.push_str(&format!("   path: {}\n", r.path));
        for c in &r.categories {
            s.push_str(&format!("   {:<8} {:<4} {}\n", c.name, c.status.as_str(), c.summary));
        }
        let findings = finding_lines(r);
        if !findings.is_empty() {
            s.push_str("   findings:\n");
            for f in findings {
                s.push_str(&format!(
                    "     {:<7} {:<18} {:<26} {}\n",
                    f.severity.as_str().to_uppercase(),
                    f.code,
                    trunc_plain(&f.loc(), 26),
                    f.message
                ));
                s.push_str(&format!("             fix: {}\n", f.fix));
                if let Some(d) = &f.detail {
                    for line in d.lines().take(5) {
                        s.push_str(&format!("             | {}\n", trunc_plain(line.trim_end(), 110)));
                    }
                }
            }
        }
        s.push('\n');
    }
    s.push_str(&summary_table(reports));
    s
}

fn md_escape(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

/// Markdown report for `--report FILE.md`.
pub fn markdown_report(reports: &[RepoReport], title: &str, generated_unix: u64) -> String {
    let mut s = String::new();
    let passed = reports.iter().filter(|r| r.passed).count();
    s.push_str(&format!(
        "# audit-agent report - {title}\n\n\
         Generated: unix {generated_unix} | audit-agent {} | targets: {} | passed: {} | failed: {}\n\n",
        env!("CARGO_PKG_VERSION"),
        reports.len(),
        passed,
        reports.len() - passed
    ));
    let cols: Vec<&str> = TABLE_CODES
        .iter()
        .copied()
        .filter(|code| reports.iter().any(|r| r.categories.iter().any(|c| category_code(&c.name) == *code)))
        .collect();
    s.push_str("| Repo | Score |");
    for c in &cols {
        s.push_str(&format!(" {c} |"));
    }
    s.push_str(" Verdict |\n|---|---:|");
    for _ in &cols {
        s.push_str("---|");
    }
    s.push_str("---|\n");
    for r in reports {
        s.push_str(&format!("| {} | {}/100 |", md_escape(&r.name), r.score));
        for code in &cols {
            let cell = match r.categories.iter().find(|c| category_code(&c.name) == *code) {
                Some(c) => c.status.as_str(),
                None => "",
            };
            s.push_str(&format!(" {cell} |"));
        }
        s.push_str(&format!(" {} |\n", if r.passed { "PASS" } else { "FAIL" }));
    }
    s.push('\n');
    for r in reports {
        s.push_str(&format!(
            "## {} - {} ({}/100)\n\n`{}`\n\n",
            r.name,
            if r.passed { "PASS" } else { "FAIL" },
            r.score,
            r.path
        ));
        s.push_str("| Category | Status | Summary |\n|---|---|---|\n");
        for c in &r.categories {
            s.push_str(&format!("| {} | {} | {} |\n", c.name, c.status.as_str(), md_escape(&c.summary)));
        }
        s.push('\n');
        let findings = finding_lines(r);
        if findings.is_empty() {
            s.push_str("No findings.\n\n");
            continue;
        }
        s.push_str("| Severity | Code | Location | Issue | Fix |\n|---|---|---|---|---|\n");
        for f in &findings {
            s.push_str(&format!(
                "| {} | `{}` | `{}` | {} | {} |\n",
                f.severity.as_str(),
                f.code,
                md_escape(&f.loc()),
                md_escape(&f.message),
                md_escape(&f.fix)
            ));
        }
        for f in findings.iter().filter(|f| f.detail.is_some()) {
            s.push_str(&format!("\n`{}` detail:\n\n```text\n", f.code));
            if let Some(d) = &f.detail {
                for line in d.lines().take(8) {
                    s.push_str(line.trim_end());
                    s.push('\n');
                }
            }
            s.push_str("```\n");
        }
        s.push('\n');
    }
    s
}

/// Machine output: tool/version, timestamp, counts, and every report with every finding.
pub fn json_report(reports: &[RepoReport]) -> String {
    let passed = reports.iter().filter(|r| r.passed).count();
    let value = json!({
        "tool": "audit-agent",
        "version": env!("CARGO_PKG_VERSION"),
        "generated_unix": unix_now(),
        "summary": {
            "targets": reports.len(),
            "passed": passed,
            "failed": reports.len() - passed,
        },
        "reports": reports,
    });
    serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<RepoReport> {
        let mut good = RepoReport {
            name: "good-repo".to_string(),
            path: "/tmp/good".to_string(),
            kind: "repo".to_string(),
            score: 0,
            passed: true,
            categories: vec![CategoryReport::from_findings("docs", vec![], false, "all good")],
            counts: Counts::default(),
            notes: vec![],
        };
        good.finalize(false);
        let mut bad = RepoReport {
            name: "bad|repo".to_string(),
            path: "/tmp/bad".to_string(),
            kind: "repo".to_string(),
            score: 0,
            passed: true,
            categories: vec![CategoryReport::from_findings(
                "secrets",
                vec![
                    Finding::new("SEC.KEY", Severity::Blocker, "hardcoded key", "remove it").at("src/main.rs", Some(7))
                ],
                false,
                "",
            )],
            counts: Counts::default(),
            notes: vec![],
        };
        bad.finalize(false);
        vec![good, bad]
    }

    #[test]
    fn human_shows_scores_and_findings() {
        let out = human_report(&sample(), "scan report");
        assert!(out.contains("targets: 2   passed: 1   failed: 1"));
        assert!(out.contains("bad|repo   FAIL   80/100"));
        assert!(out.contains("SEC.KEY"));
        assert!(out.contains("src/main.rs:7"));
        assert!(out.contains("fix: remove it"));
        assert!(out.contains("REPO"));
    }

    #[test]
    fn markdown_has_table_and_escapes_pipes() {
        let md = markdown_report(&sample(), "scan report", 42);
        assert!(md.contains("| bad\\|repo | 80/100 |"));
        assert!(!md.contains("### "));
        assert!(md.contains("| secrets | FAIL |"));
        assert!(md.contains("`src/main.rs:7`"));
    }

    #[test]
    fn json_roundtrips() {
        let js = json_report(&sample());
        let v: serde_json::Value = serde_json::from_str(&js).expect("valid json");
        assert_eq!(v["summary"]["targets"], 2);
        assert_eq!(v["reports"][1]["categories"][0]["status"], "fail");
        assert_eq!(v["reports"][1]["counts"]["blocker"], 1);
    }
}

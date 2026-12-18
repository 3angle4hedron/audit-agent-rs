//! Scan orchestration: run the configured categories for a repo, parallel across paths.

use crate::checks;
use crate::model::*;
use crate::taste;
use crate::util::*;
use std::fs;
use std::path::{Path, PathBuf};

/// Paths used when `scan` gets no arguments: `$AUDIT_AGENT_PATHS` (colon-separated),
/// then `~/.config/audit-agent/repos.txt` (one path per line, `#` comments), then `.`.
pub fn default_paths() -> Vec<PathBuf> {
    if let Ok(s) = std::env::var("AUDIT_AGENT_PATHS") {
        let v: Vec<PathBuf> = s.split(':').map(|x| x.trim()).filter(|x| !x.is_empty()).map(expand_tilde).collect();
        if !v.is_empty() {
            return v;
        }
    }
    if let Some(home) = home_dir() {
        if let Ok(text) = fs::read_to_string(home.join(".config/audit-agent/repos.txt")) {
            let v: Vec<PathBuf> = text
                .lines()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .map(expand_tilde)
                .collect();
            if !v.is_empty() {
                return v;
            }
        }
    }
    vec![PathBuf::from(".")]
}

fn failure_report(path: &Path, code: &str, message: String, fix: &str, cfg: &Config) -> RepoReport {
    let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| path.display().to_string());
    let mut report = RepoReport {
        name,
        path: path.display().to_string(),
        kind: "repo".to_string(),
        score: 0,
        passed: true,
        categories: vec![CategoryReport::from_findings(
            "build",
            vec![Finding::new(code, Severity::Blocker, message, fix)],
            cfg.major_warn,
            "",
        )],
        counts: Counts::default(),
        notes: Vec::new(),
    };
    report.finalize(cfg.major_warn);
    report
}

/// Run every requested category for one repo. `taste` (LLM) only runs with `--llm`.
pub fn scan_repo(path: &Path, cfg: &Config) -> RepoReport {
    if !path.exists() {
        return failure_report(
            path,
            "AUDIT.MISSING",
            format!("path does not exist: {}", path.display()),
            "pass an existing repo path",
            cfg,
        );
    }
    let root = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let name = root.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| root.display().to_string());
    let mut cats: Vec<CategoryReport> = Vec::new();
    if cfg.wants("build") {
        cats.push(checks::build::run(&root, cfg));
    }
    if cfg.wants("nonrust") {
        cats.push(checks::nonrust::run(&root, cfg));
    }
    if cfg.wants("secrets") {
        cats.push(checks::secrets::run(&root, cfg));
    }
    if cfg.wants("license") {
        cats.push(checks::license::run(&root, cfg));
    }
    if cfg.wants("git") {
        cats.push(checks::git::run(&root, cfg));
    }
    if cfg.wants("docs") {
        cats.push(checks::docs::run(&root, cfg));
    }
    if cfg.wants("taste") {
        if cfg.llm {
            cats.push(taste::category_for(vec![taste::input_for(&root, &name)], cfg, &format!("scan-{name}")));
        } else if matches!(&cfg.categories, Some(v) if v.iter().any(|c| c == "taste")) {
            cats.push(CategoryReport::skip("taste", "pass --llm to run the free-LLM taste review"));
        }
    }
    let mut report = RepoReport {
        name,
        path: root.display().to_string(),
        kind: "repo".to_string(),
        score: 0,
        passed: true,
        categories: cats,
        counts: Counts::default(),
        notes: Vec::new(),
    };
    report.finalize(cfg.major_warn);
    report
}

/// Scan many paths, `cfg.jobs` at a time, results in input order.
pub fn scan_paths(paths: &[PathBuf], cfg: &Config) -> Vec<RepoReport> {
    let jobs = cfg.jobs.max(1);
    let mut out: Vec<RepoReport> = Vec::with_capacity(paths.len());
    if jobs == 1 || paths.len() == 1 {
        for p in paths {
            out.push(scan_repo(p, cfg));
        }
        return out;
    }
    for chunk in paths.chunks(jobs) {
        let results: Vec<RepoReport> = std::thread::scope(|scope| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|p| {
                    let c = cfg.clone();
                    scope.spawn(move || scan_repo(p, &c))
                })
                .collect();
            handles
                .into_iter()
                .zip(chunk.iter())
                .map(|(h, p)| match h.join() {
                    Ok(r) => r,
                    Err(_) => failure_report(
                        p,
                        "AUDIT.PANIC",
                        "scan thread panicked".to_string(),
                        "re-run this path alone; if it panics again, file a bug with the path",
                        cfg,
                    ),
                })
                .collect()
        });
        out.extend(results);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_path_is_a_failed_report() {
        let r = scan_repo(Path::new("/nonexistent/audit-agent-path"), &Config::new());
        assert!(!r.passed);
        assert!(r.categories[0].findings.iter().any(|f| f.code == "AUDIT.MISSING"));
    }

    #[test]
    fn default_paths_prefers_env() {
        std::env::set_var("AUDIT_AGENT_PATHS", "/tmp/a:/tmp/b");
        let v = default_paths();
        std::env::remove_var("AUDIT_AGENT_PATHS");
        assert_eq!(v, vec![PathBuf::from("/tmp/a"), PathBuf::from("/tmp/b")]);
    }
}

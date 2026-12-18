//! Category `git`: worktree cleanliness, push state vs origin, .gitignore hygiene,
//! committed secret/build paths, and the latest GitHub Actions run for HEAD.

use crate::model::*;
use crate::util::*;
use std::path::Path;
use std::time::Duration;

const NAME: &str = "git";

#[derive(Debug, PartialEq, Eq)]
pub enum CiState {
    None,
    Ok(String, String),
    Bad(String, String, String),
    Pending(String, String),
}

/// Parse `gh run list --json conclusion,status,name,url` output.
pub fn parse_ci(json: &str) -> CiState {
    let v: serde_json::Value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(_) => return CiState::None,
    };
    let Some(first) = v.as_array().and_then(|a| a.first()) else {
        return CiState::None;
    };
    let name = first["name"].as_str().unwrap_or("CI").to_string();
    let url = first["url"].as_str().unwrap_or("").to_string();
    let status = first["status"].as_str().unwrap_or("");
    let conclusion = first["conclusion"].as_str().unwrap_or("");
    match conclusion {
        "success" => CiState::Ok(name, url),
        "failure" | "cancelled" | "timed_out" | "startup_failure" | "action_required" => {
            CiState::Bad(name, conclusion.to_string(), url)
        }
        _ => CiState::Pending(name, if status.is_empty() { "unknown".to_string() } else { status.to_string() }),
    }
}

fn check_worktree(root: &Path, findings: &mut Vec<Finding>) {
    let Some(o) = git(&["status", "--porcelain"], root, Duration::from_secs(15)) else {
        return;
    };
    if !o.ok() {
        return;
    }
    let lines: Vec<&str> = o.stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return;
    }
    findings.push(
        Finding::new(
            "GIT.DIRTY",
            Severity::Minor,
            format!("worktree has {} uncommitted path(s)", lines.len()),
            "commit or stash before treating this checkout as a release candidate",
        )
        .with_detail(lines.iter().take(6).cloned().collect::<Vec<_>>().join("\n")),
    );
}

fn check_pushed(root: &Path, findings: &mut Vec<Finding>) {
    let head = git(&["rev-parse", "HEAD"], root, Duration::from_secs(10))
        .map(|o| o.stdout.trim().to_string())
        .unwrap_or_default();
    if head.is_empty() {
        findings.push(Finding::new(
            "GIT.HEAD",
            Severity::Major,
            "could not read HEAD (no commits yet)",
            "make the first commit and push it to origin",
        ));
        return;
    }
    match run_timeout("git", &["ls-remote", "origin", "HEAD"], Some(root), &[], Duration::from_secs(25)) {
        Err(e) => findings.push(Finding::new(
            "GIT.REMOTE",
            Severity::Minor,
            format!("could not run git ls-remote: {e}"),
            "install git and check the origin remote",
        )),
        Ok(o) if o.ok() => {
            let remote = o.stdout.split_whitespace().next().unwrap_or("").to_string();
            if remote.is_empty() {
                findings.push(Finding::new(
                    "GIT.REMOTE",
                    Severity::Major,
                    "origin has no HEAD ref (never pushed)",
                    "git push -u origin HEAD",
                ));
            } else if remote != head {
                findings.push(
                    Finding::new(
                        "GIT.PUSHED",
                        Severity::Major,
                        format!(
                            "local HEAD {} is not on origin (origin HEAD {})",
                            short_hash(&head),
                            short_hash(&remote)
                        ),
                        "git push origin HEAD",
                    )
                    .with_detail(format!("local HEAD  {head}\norigin HEAD {remote}")),
                );
            } else {
                findings.push(Finding::new(
                    "GIT.PUSHED",
                    Severity::Info,
                    format!("local HEAD {} == origin HEAD", short_hash(&head)),
                    "no action",
                ));
            }
        }
        Ok(o) => findings.push(
            Finding::new(
                "GIT.REMOTE",
                Severity::Major,
                format!("git ls-remote origin HEAD failed: {}", first_line(&o.combined())),
                "add an origin remote and push: `git remote add origin <url> && git push -u origin HEAD`",
            )
            .with_detail(o.brief(4)),
        ),
    }
}

fn check_ignore(root: &Path, findings: &mut Vec<Finding>) {
    let Some(text) = read_text(&root.join(".gitignore")) else {
        findings.push(Finding::new(
            "GIT.IGNORE",
            Severity::Major,
            "no .gitignore",
            "add .gitignore with /target, .env, .env.*, *.key and *.pem",
        ));
        return;
    };
    let pats: Vec<&str> = text.lines().map(|l| l.trim()).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    let has_env = pats.iter().any(|p| *p == ".env" || *p == "*.env" || p.contains(".env"));
    if !has_env {
        findings.push(Finding::new(
            "GIT.IGNORE_ENV",
            Severity::Major,
            ".gitignore does not ignore .env",
            "add `.env` and `.env.*` to .gitignore",
        ));
    }
    let has_keys = pats.iter().any(|p| {
        p.contains("*.key")
            || p.contains("*.pem")
            || p.contains("*.p12")
            || p.contains("*.pfx")
            || p.contains("id_rsa")
            || p.contains("secret")
    });
    if !has_keys {
        findings.push(Finding::new(
            "GIT.IGNORE_KEYS",
            Severity::Minor,
            ".gitignore does not ignore key material (*.key, *.pem)",
            "add *.key, *.pem (and *.p12) to .gitignore",
        ));
    }
}

fn check_tracked(root: &Path, findings: &mut Vec<Finding>) {
    let Some(o) = git(&["ls-files"], root, Duration::from_secs(20)) else {
        return;
    };
    if !o.ok() {
        return;
    }
    let mut bad: Vec<String> = Vec::new();
    for f in o.stdout.lines() {
        let f = f.trim();
        if f.is_empty() {
            continue;
        }
        let name = f.rsplit('/').next().unwrap_or(f);
        let is_env = name == ".env"
            || (name.starts_with(".env.") && !matches!(name, ".env.example" | ".env.sample" | ".env.template"));
        let is_key = f.ends_with(".pem")
            || f.ends_with(".key")
            || f.ends_with(".p12")
            || f.ends_with(".pfx")
            || name == "id_rsa"
            || name == "id_ed25519";
        let in_target = f.starts_with("target/") || f.contains("/target/");
        if is_env || is_key || in_target {
            bad.push(f.to_string());
        }
    }
    if !bad.is_empty() {
        let shown: Vec<String> = bad.iter().take(3).cloned().collect();
        findings.push(
            Finding::new(
                "GIT.TRACKED",
                Severity::Blocker,
                format!("{} secret/build path(s) committed to git: {}", bad.len(), shown.join(", ")),
                "git rm --cached the file, rotate anything exposed, and add it to .gitignore",
            )
            .with_detail(bad.join("\n")),
        );
    }
}

fn check_ci(root: &Path, findings: &mut Vec<Finding>) {
    let head = match git(&["rev-parse", "HEAD"], root, Duration::from_secs(10)) {
        Some(o) if o.ok() => o.stdout.trim().to_string(),
        _ => return,
    };
    match run_timeout(
        "gh",
        &["run", "list", "--commit", &head, "--limit", "1", "--json", "conclusion,status,name,url"],
        Some(root),
        &[],
        Duration::from_secs(25),
    ) {
        Err(_) => findings.push(Finding::new(
            "GIT.CI",
            Severity::Info,
            "gh CLI not available; CI status not checked",
            "install gh and run `gh auth login` to include CI status",
        )),
        Ok(o) if !o.ok() => findings.push(Finding::new(
            "GIT.CI",
            Severity::Info,
            format!("gh run list failed (exit {}); CI status not checked", o.code.unwrap_or(-1)),
            "run `gh auth login` or check the workflow run in the browser",
        )),
        Ok(o) => match parse_ci(&o.stdout) {
            CiState::None => findings.push(Finding::new(
                "GIT.NO_CI",
                Severity::Minor,
                "no GitHub Actions run found for HEAD",
                "push the branch, let CI run, then re-scan",
            )),
            CiState::Ok(name, url) => findings.push(
                Finding::new("GIT.CI", Severity::Info, format!("latest CI run for HEAD: {name} success"), "no action")
                    .with_detail(url),
            ),
            CiState::Bad(name, conclusion, url) => findings.push(
                Finding::new(
                    "GIT.CI",
                    Severity::Major,
                    format!("latest CI run for HEAD is {conclusion} ({name})"),
                    "open the failing run, fix it and push",
                )
                .with_detail(url),
            ),
            CiState::Pending(name, status) => findings.push(Finding::new(
                "GIT.CI",
                Severity::Info,
                format!("latest CI run for HEAD is {status} ({name})"),
                "wait for it to finish, then re-scan",
            )),
        },
    }
}

pub fn run(root: &Path, cfg: &Config) -> CategoryReport {
    if !is_git(root) {
        return CategoryReport::skip(NAME, "not a git repository; git and CI hygiene skipped");
    }
    let mut findings: Vec<Finding> = Vec::new();
    check_worktree(root, &mut findings);
    check_pushed(root, &mut findings);
    check_ignore(root, &mut findings);
    check_tracked(root, &mut findings);
    check_ci(root, &mut findings);
    CategoryReport::from_findings(
        NAME,
        findings,
        cfg.major_warn,
        "clean worktree; HEAD pushed; .gitignore covers .env and keys; CI green",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gh_run_json() {
        let ok = r#"[{"conclusion":"success","status":"completed","name":"CI","url":"https://x/1"}]"#;
        assert_eq!(parse_ci(ok), CiState::Ok("CI".to_string(), "https://x/1".to_string()));
        let bad = r#"[{"conclusion":"failure","status":"completed","name":"CI","url":"https://x/2"}]"#;
        assert!(matches!(parse_ci(bad), CiState::Bad(_, c, _) if c == "failure"));
        let pending = r#"[{"conclusion":null,"status":"in_progress","name":"CI","url":"https://x/3"}]"#;
        assert!(matches!(parse_ci(pending), CiState::Pending(_, s) if s == "in_progress"));
        assert_eq!(parse_ci("[]"), CiState::None);
        assert_eq!(parse_ci("not json"), CiState::None);
    }
}

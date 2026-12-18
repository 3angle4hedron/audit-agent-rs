//! Category `secrets`: hardcoded credentials, personal paths/handles, private persona
//! text. Runs on git-tracked files when available, otherwise on the walked tree.

use crate::model::*;
use crate::util::*;
use regex::Regex;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

const NAME: &str = "secrets";

struct Rule {
    code: &'static str,
    severity: Severity,
    message: &'static str,
    fix: &'static str,
}

fn rule(code: &'static str, severity: Severity, pat: &str, message: &'static str, fix: &'static str) -> (Rule, Regex) {
    (Rule { code, severity, message, fix }, Regex::new(pat).expect("secret regex"))
}

fn secret_rules() -> Vec<(Rule, Regex)> {
    vec![
        rule(
            "SEC.KEY",
            Severity::Blocker,
            r"(?:sk-(?:ant-)?[A-Za-z0-9_\-]{20,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|xox[baprs]-[A-Za-z0-9\-]{10,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_\-]{30,}|glpat-[A-Za-z0-9_\-]{16,}|-----BEGIN (?:[A-Z0-9 ]+ )?PRIVATE KEY-----)",
            "possible hardcoded credential or private key",
            "remove the secret, rotate it, and load it from the environment or a 0600 file",
        ),
        rule(
            "SEC.BEARER",
            Severity::Blocker,
            r"Bearer\s+[A-Za-z0-9._~+/=\-]{20,}",
            "literal bearer token in a shipped file",
            "read the token from the environment; never commit a literal Authorization header",
        ),
    ]
}

/// Home-directory names that are generic, not a person's account.
fn home_name_allowed(name: &str) -> bool {
    matches!(
        name,
        "runner"
            | "user"
            | "you"
            | "linuxbrew"
            | "example"
            | "yourname"
            | "username"
            | "me"
            | "someone"
            | "demo"
            | "mounts"
            | "test"
            | "dev"
            | "foo"
            | "alice"
            | "bob"
            | "guest"
            | "nobody"
    )
}

/// "hunter" + "laidlaw" split at compile time so this source file never contains the
/// literal it bans.
fn banned_handle() -> String {
    format!("{}{}", concat!("hun", "ter"), concat!("laid", "law"))
}

fn persona_rules() -> Vec<(Rule, Regex)> {
    let eni_pat = format!(r"\b{}\b", concat!("E", "NI"));
    let roleplay_pat = concat!(
        r"(?i)\b(?:",
        "jail",
        "break",
        r"|(?:you are|act as|pretend to be|roleplay as) (?:",
        "e",
        "ni|lo",
        r")\b)"
    );
    vec![
        rule(
            "SEC.PERSONA",
            Severity::Major,
            &eni_pat,
            "private assistant persona token in a shipped file",
            "keep private persona text out of shipped repos; use a placeholder",
        ),
        rule(
            "SEC.ROLEPLAY",
            Severity::Major,
            roleplay_pat,
            "persona roleplay phrasing in a shipped file",
            "remove private roleplay/persona text from shipped repos",
        ),
    ]
}

/// Files to scan: git-tracked when the target is a git repo, else the walked tree.
fn source_files(root: &Path) -> Vec<PathBuf> {
    if is_git(root) {
        if let Some(o) = git(&["ls-files"], root, Duration::from_secs(20)) {
            if o.ok() {
                let mut out: Vec<PathBuf> = o
                    .stdout
                    .lines()
                    .map(|l| l.trim())
                    .filter(|l| !l.is_empty())
                    .map(|l| root.join(l))
                    .filter(|p| p.is_file())
                    .collect();
                out.sort();
                return out;
            }
        }
    }
    walk(root, SKIP_DIRS)
}

pub fn run(root: &Path, cfg: &Config) -> CategoryReport {
    let files = source_files(root);
    let all_rules = secret_rules().into_iter().chain(persona_rules()).collect::<Vec<_>>();
    let path_re = Regex::new(r"(?:/home/|/Users/|/media/)([A-Za-z0-9._-]+)/").expect("path regex");
    let handle = banned_handle();
    let mut findings: Vec<Finding> = Vec::new();
    let mut seen: BTreeSet<(String, String, u32)> = BTreeSet::new();
    let mut scanned = 0usize;

    let push =
        |findings: &mut Vec<Finding>, seen: &mut BTreeSet<(String, String, u32)>, f: Finding, relf: &str, line: u32| {
            let key = (f.code.clone(), relf.to_string(), line);
            if seen.insert(key) && findings.len() < 300 {
                findings.push(f);
            }
        };

    for file in &files {
        let Some(text) = read_text(file) else {
            continue;
        };
        scanned += 1;
        let relf = rel(file, root);
        for (rule, re) in &all_rules {
            for m in re.find_iter(&text) {
                let line = line_of(&text, m.start());
                push(
                    &mut findings,
                    &mut seen,
                    Finding::new(rule.code, rule.severity, rule.message, rule.fix).at(relf.clone(), Some(line)),
                    &relf,
                    line,
                );
            }
        }
        for c in path_re.captures_iter(&text) {
            let name = &c[1];
            if home_name_allowed(name) {
                continue;
            }
            let start = c.get(0).map(|m| m.start()).unwrap_or(0);
            let line = line_of(&text, start);
            push(
                &mut findings,
                &mut seen,
                Finding::new(
                    "SEC.PATH",
                    Severity::Blocker,
                    format!("personal home path under /home/{name}/... in a shipped file"),
                    "use ~ or $HOME in docs and scripts, or a placeholder path",
                )
                .at(relf.clone(), Some(line)),
                &relf,
                line,
            );
        }
        for (i, _) in text.match_indices(handle.as_str()) {
            let after = &text[i + handle.len()..];
            if after.starts_with("work") {
                continue;
            }
            let line = line_of(&text, i);
            push(
                &mut findings,
                &mut seen,
                Finding::new(
                    "SEC.HANDLE",
                    Severity::Major,
                    "personal GitHub handle outside a repository URL",
                    "use a placeholder handle outside github.com/<owner>/<repo> links",
                )
                .at(relf.clone(), Some(line)),
                &relf,
                line,
            );
        }
        if findings.len() >= 300 {
            break;
        }
    }
    if findings.len() >= 300 {
        findings.push(Finding::new(
            "SEC.MANY",
            Severity::Major,
            "more than 300 secret/privacy hits; scan truncated",
            "clean the first 300 hits, then re-scan",
        ));
    }
    let ok = format!("{scanned} file(s) scanned; no secrets, personal paths or persona text");
    CategoryReport::from_findings(NAME, findings, cfg.major_warn, &ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_allowlist_is_generic() {
        assert!(home_name_allowed("runner"));
        assert!(!home_name_allowed("hunter"));
    }

    #[test]
    fn secret_regex_matches_components() {
        let rules = secret_rules();
        let key = format!("{}{}", "sk-", "TESTTESTTESTTESTTESTTEST");
        assert!(rules[0].1.is_match(&key));
        assert!(!rules[0].1.is_match("sk-short"));
        let pat = format!("{}{}", "gh", "p_0123456789abcdefghijklmnopqrstuvwxyz");
        assert!(rules[0].1.is_match(&pat));
    }

    #[test]
    fn persona_rules_match_only_roleplay_forms() {
        let rules = persona_rules();
        assert!(!rules[0].1.is_match("denied and generic"));
        assert!(rules[0].1.is_match(&format!("call {}", concat!("E", "NI"))));
        assert!(!rules[1].1.is_match("act as a helpful reviewer"));
        assert!(rules[1].1.is_match(&format!("act as {}", concat!("e", "ni"))));
    }
}

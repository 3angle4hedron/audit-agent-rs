//! Category `license`: LICENSE, copyleft markers, README stack/credits, and relative
//! markdown links that resolve to real files.

use crate::model::*;
use crate::util::*;
use regex::Regex;
use std::path::{Path, PathBuf};

const NAME: &str = "license";

const LICENSE_NAMES: &[&str] = &["LICENSE", "LICENSE.md", "LICENSE.txt", "COPYING"];

/// Sibling files that hold the full MIT text when `LICENSE` is a dual-licence pointer.
const MIT_SIBLING_NAMES: &[&str] = &["LICENSE-MIT", "LICENSE-MIT.md", "LICENSE-MIT.txt"];

fn has_mit_text(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    low.contains("mit license") && low.contains("permission is hereby granted")
}

fn mit_text_present(root: &Path, license_text: &str) -> bool {
    if has_mit_text(license_text) {
        return true;
    }
    MIT_SIBLING_NAMES
        .iter()
        .any(|n| root.join(n).is_file() && read_text(&root.join(n)).map(|t| has_mit_text(&t)).unwrap_or(false))
}

fn check_license(root: &Path, findings: &mut Vec<Finding>) {
    let found = LICENSE_NAMES.iter().map(|n| root.join(n)).find(|p| p.is_file());
    let Some(p) = found else {
        findings.push(
            Finding::new(
                "LIC.MISSING",
                Severity::Blocker,
                "no LICENSE file at the repo root",
                "add LICENSE with the MIT license text (copyright holder and year)",
            )
            .at("LICENSE", None),
        );
        return;
    };
    let relp = rel(&p, root);
    let text = read_text(&p).unwrap_or_default();
    let low = text.to_ascii_lowercase();
    let is_mit = mit_text_present(root, &text);
    let copyleft = low.contains("gnu affero") || low.contains("agpl") || low.contains("gnu general public");
    if copyleft {
        findings.push(
            Finding::new(
                "LIC.COPYLEFT",
                Severity::Blocker,
                "LICENSE is copyleft (AGPL/GPL); this stack ships MIT",
                "replace with MIT or document why the copyleft applies",
            )
            .at(relp.clone(), None),
        );
    } else if !is_mit {
        findings.push(
            Finding::new(
                "LIC.UNKNOWN",
                Severity::Blocker,
                "LICENSE is present but is not the expected MIT text",
                "use the MIT license text (MIT License + permission grant)",
            )
            .at(relp.clone(), None),
        );
    }
    if low.contains("all rights reserved") {
        findings.push(
            Finding::new(
                "LIC.RESERVED",
                Severity::Major,
                "LICENSE says 'All rights reserved' next to an open-source grant",
                "remove the contradictory phrase",
            )
            .at(relp.clone(), None),
        );
    }
}

fn readme_checks(root: &Path, findings: &mut Vec<Finding>) {
    let Some(text) = read_text(&root.join("README.md")) else {
        return; // README presence is the docs category's blocker
    };
    let has_stack = text.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with('#') && t.to_ascii_lowercase().contains("stack")
    });
    if !has_stack {
        findings.push(
            Finding::new(
                "LIC.STACK",
                Severity::Major,
                "README has no Stack section",
                "add `## Stack` (or `## Get the whole stack`) listing the sibling repos",
            )
            .at("README.md", None),
        );
    }
    let low = text.to_ascii_lowercase();
    let has_credit = low.contains("inspired by")
        || text.lines().any(|l| {
            let t = l.trim_start();
            t.starts_with('#') && t.to_ascii_lowercase().contains("credit")
        });
    if !has_credit {
        findings.push(
            Finding::new(
                "LIC.CREDITS",
                Severity::Minor,
                "README has no Credits section or `inspired by` line",
                "add a Credits section or an `inspired by` line for borrowed ideas/tools",
            )
            .at("README.md", None),
        );
    }
}

fn md_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for n in ["README.md", "ARCHITECTURE.md", "CONTRIBUTING.md", "SECURITY.md", "CHANGELOG.md", "RELEASE_NOTES.md"] {
        let p = root.join(n);
        if p.is_file() {
            out.push(p);
        }
    }
    let docs = root.join("docs");
    if docs.is_dir() {
        for p in walk(&docs, SKIP_DIRS) {
            if p.extension().map(|e| e == "md").unwrap_or(false) {
                out.push(p);
            }
        }
    }
    out
}

fn resolve_target(base: &Path, root: &Path, target: &str) -> Option<PathBuf> {
    let t = target.trim().trim_start_matches('<').trim_end_matches('>');
    if t.is_empty()
        || t.starts_with('#')
        || t.starts_with("http://")
        || t.starts_with("https://")
        || t.starts_with("mailto:")
        || t.starts_with("tel:")
        || t.starts_with("data:")
        || t.contains("://")
        || t.contains('{')
        || t.contains('$')
    {
        return None;
    }
    let path_part = t.split('#').next().unwrap_or("").split('?').next().unwrap_or("");
    if path_part.is_empty() {
        return None;
    }
    let candidate =
        if let Some(stripped) = path_part.strip_prefix('/') { root.join(stripped) } else { base.join(path_part) };
    Some(candidate)
}

fn check_links(root: &Path, findings: &mut Vec<Finding>) {
    let link_re = Regex::new(r#"\[[^\]\n]*\]\(([^)\s]+)(?:\s+"[^"]*")?\)"#).expect("link regex");
    let img_re = Regex::new(r#"(?i)<img[^>]*\bsrc\s*=\s*"([^"]+)""#).expect("img regex");
    let href_re = Regex::new(r#"(?i)<a[^>]*\bhref\s*=\s*"([^"]+)""#).expect("href regex");
    let mut broken = 0usize;
    let mut checked = 0usize;
    let mut capped = 0usize;
    for md in md_files(root) {
        let Some(text) = read_text(&md) else {
            continue;
        };
        // Fenced blocks become blank lines; inline code spans are dropped from the parse
        // (no newlines inside, so line numbers stay valid).
        let clean = strip_markdown_code(&text);
        let relmd = rel(&md, root);
        let base = md.parent().unwrap_or(root);
        let mut targets: Vec<(String, u32)> = Vec::new();
        for re in [&link_re, &img_re, &href_re] {
            for c in re.captures_iter(&clean) {
                if let Some(m) = c.get(1) {
                    targets.push((m.as_str().to_string(), line_of(&clean, m.start())));
                }
            }
        }
        let mut seen: Vec<String> = Vec::new();
        for (t, line) in targets {
            let Some(candidate) = resolve_target(base, root, &t) else {
                continue;
            };
            if seen.contains(&t) {
                continue;
            }
            seen.push(t.clone());
            checked += 1;
            if candidate.exists() {
                continue;
            }
            broken += 1;
            if capped < 25 {
                capped += 1;
                findings.push(
                    Finding::new(
                        "LIC.LINK",
                        Severity::Major,
                        format!("broken relative link `{t}`"),
                        "fix the path or remove the link",
                    )
                    .at(relmd.clone(), Some(line)),
                );
            }
        }
    }
    if broken > capped {
        findings.push(Finding::new(
            "LIC.LINK",
            Severity::Major,
            format!("{} more broken relative links", broken - capped),
            "run a link check over README and docs",
        ));
    }
    if broken == 0 && checked > 0 {
        findings.push(Finding::new(
            "LIC.LINKS",
            Severity::Info,
            format!("{checked} relative markdown link(s) resolve"),
            "no action",
        ));
    }
}

pub fn run(root: &Path, cfg: &Config) -> CategoryReport {
    let mut findings: Vec<Finding> = Vec::new();
    check_license(root, &mut findings);
    readme_checks(root, &mut findings);
    check_links(root, &mut findings);
    CategoryReport::from_findings(
        NAME,
        findings,
        cfg.major_warn,
        "MIT LICENSE; README stack/credits present; relative links resolve",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("audit-agent-lic-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn relative_and_external_targets() {
        let root = Path::new("/tmp/x");
        let base = root;
        assert_eq!(resolve_target(base, root, "docs/img/a.png"), Some(PathBuf::from("/tmp/x/docs/img/a.png")));
        assert_eq!(resolve_target(base, root, "/LICENSE"), Some(PathBuf::from("/tmp/x/LICENSE")));
        assert_eq!(resolve_target(base, root, "https://example.com"), None);
        assert_eq!(resolve_target(base, root, "#anchor"), None);
        assert_eq!(resolve_target(base, root, "docs/a.md#frag"), Some(PathBuf::from("/tmp/x/docs/a.md")));
    }

    #[test]
    fn missing_license_is_a_blocker() {
        let d = tmpdir("nolic");
        let mut f = Vec::new();
        check_license(&d, &mut f);
        assert!(f.iter().any(|x| x.code == "LIC.MISSING" && x.severity == Severity::Blocker));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn mit_license_passes() {
        let d = tmpdir("mit");
        fs::write(d.join("LICENSE"), "MIT License\n\nPermission is hereby granted, free of charge\n").unwrap();
        let mut f = Vec::new();
        check_license(&d, &mut f);
        assert!(f.is_empty(), "{f:?}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn dual_licence_pointer_passes() {
        let d = tmpdir("dual");
        fs::write(d.join("LICENSE"), "dual-licensed under MIT OR Apache-2.0; see LICENSE-MIT\n").unwrap();
        fs::write(d.join("LICENSE-MIT"), "MIT License\n\nPermission is hereby granted, free of charge\n").unwrap();
        let mut f = Vec::new();
        check_license(&d, &mut f);
        assert!(f.iter().all(|x| x.code != "LIC.UNKNOWN"), "{f:?}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn broken_link_is_flagged() {
        let d = tmpdir("link");
        fs::write(d.join("README.md"), "## Stack\n\nsee [docs](docs/nope.md)\n").unwrap();
        let mut f = Vec::new();
        check_links(&d, &mut f);
        assert!(f.iter().any(|x| x.code == "LIC.LINK"));
        let _ = fs::remove_dir_all(&d);
    }
}

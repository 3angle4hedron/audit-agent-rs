//! Category `docs`: README structure, badges, hero image, required sections, banned
//! AI-slop phrasing, placeholders, long lines, duplicated paragraphs and file naming.

use crate::model::*;
use crate::util::*;
use regex::Regex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const NAME: &str = "docs";

/// Banned phrases (pattern, human label). Matched case-insensitively on README/docs.
const SLOP: &[(&str, &str)] = &[
    (r"(?i)\bdevastating\b", "devastating"),
    (r"(?i)\bdelv(?:e|es|ed|ing)\b", "delve"),
    (r"(?i)\btapestry\b", "tapestry"),
    (r"(?i)\bjourney\b", "journey"),
    (r"(?i)\bseamless(?:ly)?\b", "seamless"),
    (r"(?i)\bunlock(?:s|ed|ing)?\b", "unlock"),
    (r"(?i)\bgame[- ]changer\b", "game-changer"),
    (r"(?i)\brobust solution\b", "robust solution"),
    (r"(?i)\bnot just [^.;\n]{1,40}? but\b", "not just X but Y"),
    (r"(?i)\bit'?s not [^.;\n]{1,40}?, but\b", "it's not X, but Y"),
    (r"(?i)\bnot [a-z][^.;\n]{0,30}, but\b", "not X, but Y"),
];

const REQUIRED_SECTIONS: &[(&str, &str)] = &[
    ("About", r"(?i)^#{1,4}\s+.*\babout\b"),
    ("Quick start", r"(?i)^#{1,4}\s+.*(quick ?start|getting started|one command|get started)"),
    ("Install", r"(?i)^#{1,4}\s+.*install"),
    ("Stack", r"(?i)^#{1,4}\s+.*stack"),
    ("Requirements", r"(?i)^#{1,4}\s+.*(requirement|prerequisite)"),
    ("Tests", r"(?i)^#{1,4}\s+.*\btests?\b"),
    ("License", r"(?i)^#{1,4}\s+.*license"),
];

fn readme_doc_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let readme = root.join("README.md");
    if readme.is_file() {
        out.push(readme);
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

/// Local image targets referenced by a markdown file, in order.
fn local_images(text: &str) -> Vec<String> {
    let md_img = Regex::new(r"!\[[^\]\n]*\]\(\s*([^)\s]+)").expect("md image regex");
    let html_img = Regex::new(r#"(?i)<img[^>]*\bsrc\s*=\s*"([^"]+)""#).expect("html image regex");
    let clean = strip_code_fences(text);
    let mut out: Vec<(usize, String)> = Vec::new();
    for re in [&md_img, &html_img] {
        for c in re.captures_iter(&clean) {
            if let Some(m) = c.get(1) {
                out.push((m.start(), m.as_str().trim().to_string()));
            }
        }
    }
    out.sort_by_key(|(i, _)| *i);
    out.into_iter()
        .map(|(_, t)| t)
        .filter(|t| !t.starts_with("http://") && !t.starts_with("https://") && !t.contains("://"))
        .collect()
}

fn check_readme_structure(root: &Path, readme: &str, findings: &mut Vec<Finding>) {
    let badge_count =
        readme.matches("[![").count().max(readme.matches("shields.io").count()).max(readme.matches("badgen").count());
    if badge_count < 2 {
        findings.push(Finding::new(
            "DOC.BADGES",
            Severity::Major,
            format!("README has {badge_count} badge(s); expected at least 2"),
            "add status badges under the title (build, license, platform, version)",
        ));
    }

    let images = local_images(readme);
    match images.first() {
        None => findings.push(Finding::new(
            "DOC.HERO",
            Severity::Major,
            "README has no local hero image",
            "add docs/img/hero.png (a real run of the tool) and reference it near the title",
        )),
        Some(first) => {
            let p = root.join(first);
            match std::fs::metadata(&p) {
                Err(_) => findings.push(Finding::new(
                    "DOC.HERO",
                    Severity::Blocker,
                    format!("hero image `{first}` is referenced but missing"),
                    "commit the image file or fix the path",
                )),
                Ok(m) if m.len() == 0 => findings.push(Finding::new(
                    "DOC.HERO",
                    Severity::Blocker,
                    format!("hero image `{first}` is empty (0 bytes)"),
                    "render the real screenshot again and commit it",
                )),
                Ok(m) if m.len() < 256 => findings.push(Finding::new(
                    "DOC.HERO",
                    Severity::Minor,
                    format!("hero image `{first}` is only {} bytes", m.len()),
                    "use a real screenshot, not a placeholder pixel",
                )),
                Ok(_) => {}
            }
        }
    }

    let mut missing: Vec<&str> = Vec::new();
    for (label, pat) in REQUIRED_SECTIONS {
        let re = Regex::new(pat).expect("section regex");
        if !readme.lines().any(|l| re.is_match(l)) {
            missing.push(label);
        }
    }
    if !missing.is_empty() {
        findings.push(Finding::new(
            "DOC.SECTIONS",
            Severity::Major,
            format!("README is missing section(s): {}", missing.join(", ")),
            "add the missing headings (About, Quick start, Install, Stack, Requirements, Tests, License)",
        ));
    }
}

fn check_docs_presence(root: &Path, findings: &mut Vec<Finding>) {
    let manual = find_doc(root, "docs", "manual");
    if manual.is_none() {
        findings.push(Finding::new(
            "DOC.MANUAL",
            Severity::Minor,
            "docs/MANUAL.md is missing",
            "document every command and check in docs/MANUAL.md",
        ));
    }
    if !root.join("CHANGELOG.md").is_file() {
        findings.push(Finding::new(
            "DOC.CHANGELOG",
            Severity::Minor,
            "CHANGELOG.md is missing",
            "add CHANGELOG.md with one section per version",
        ));
    }
    if !root.join("RELEASE_NOTES.md").is_file() {
        findings.push(Finding::new(
            "DOC.RELEASE_NOTES",
            Severity::Info,
            "RELEASE_NOTES.md is missing",
            "add RELEASE_NOTES.md for the release workflow's notes-file",
        ));
    }
}

fn find_doc(root: &Path, dir: &str, needle: &str) -> Option<PathBuf> {
    let d = root.join(dir);
    if !d.is_dir() {
        return None;
    }
    walk(&d, SKIP_DIRS).into_iter().find(|p| {
        let n = p.file_name().map(|f| f.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        p.extension().map(|e| e == "md").unwrap_or(false) && n.contains(needle)
    })
}

fn check_slop_and_text(root: &Path, findings: &mut Vec<Finding>) {
    let slop: Vec<(Regex, &str)> = SLOP.iter().map(|(p, label)| (Regex::new(p).expect("slop regex"), *label)).collect();
    let placeholder = Regex::new(r"(?i)lorem ipsum|\bTODO\b|\bTBD\b|coming soon|landing shortly|placeholder text")
        .expect("placeholder regex");
    let mut slop_hits = 0usize;
    let mut ph_hits = 0usize;
    let mut capped_slop = 0usize;
    let mut capped_ph = 0usize;

    for md in readme_doc_files(root) {
        let Some(text) = read_text(&md) else {
            continue;
        };
        let clean = strip_markdown_code(&text);
        let relmd = rel(&md, root);
        for (re, label) in &slop {
            for m in re.find_iter(&clean) {
                slop_hits += 1;
                if capped_slop < 30 {
                    capped_slop += 1;
                    findings.push(
                        Finding::new(
                            "DOC.SLOP",
                            Severity::Major,
                            format!("banned AI-slop phrase `{label}`"),
                            "rewrite the sentence with a concrete, checkable claim",
                        )
                        .at(relmd.clone(), Some(line_of(&clean, m.start()))),
                    );
                }
            }
        }
        for m in placeholder.find_iter(&clean) {
            ph_hits += 1;
            if capped_ph < 20 {
                capped_ph += 1;
                findings.push(
                    Finding::new(
                        "DOC.PLACEHOLDER",
                        Severity::Minor,
                        format!("placeholder text `{}` in docs", truncate_chars(m.as_str(), 30)),
                        "replace with the real state (shipped, not published, declined) or remove",
                    )
                    .at(relmd.clone(), Some(line_of(&clean, m.start()))),
                );
            }
        }
        // long lines (> 400 chars)
        let mut long_count = 0usize;
        let mut first_long: Option<(u32, usize)> = None;
        for (i, line) in text.lines().enumerate() {
            let n = line.chars().count();
            if n > 400 {
                long_count += 1;
                if first_long.is_none() {
                    first_long = Some(((i + 1) as u32, n));
                }
            }
        }
        if let Some((line, longest)) = first_long {
            findings.push(
                Finding::new(
                    "DOC.LONGLINE",
                    Severity::Minor,
                    format!("{long_count} line(s) over 400 characters (longest {longest})"),
                    "wrap prose and tables to a readable width",
                )
                .at(relmd.clone(), Some(line)),
            );
        }
        // duplicated paragraphs
        let mut counts: BTreeMap<String, (u32, usize)> = BTreeMap::new();
        let mut para = String::new();
        let mut para_start = 0u32;
        for (i, line) in clean.lines().enumerate() {
            let t = line.trim();
            if t.is_empty() {
                if !para.trim().is_empty() {
                    let norm: Vec<&str> = para.split_whitespace().collect();
                    let key = norm.join(" ");
                    if key.chars().count() >= 120 {
                        let e = counts.entry(key).or_insert((para_start, 0));
                        e.1 += 1;
                    }
                }
                para.clear();
                para_start = 0;
            } else {
                if para.is_empty() {
                    para_start = (i + 1) as u32;
                }
                para.push_str(t);
                para.push(' ');
            }
        }
        if !para.trim().is_empty() {
            let norm: Vec<&str> = para.split_whitespace().collect();
            let key = norm.join(" ");
            if key.chars().count() >= 120 {
                let e = counts.entry(key).or_insert((para_start, 0));
                e.1 += 1;
            }
        }
        for (_, (line, n)) in counts {
            if n > 1 {
                findings.push(
                    Finding::new(
                        "DOC.DUPLICATE",
                        Severity::Minor,
                        format!("paragraph repeated {n} times"),
                        "delete the duplicate paragraph",
                    )
                    .at(relmd.clone(), Some(line)),
                );
            }
        }
    }
    if slop_hits > capped_slop {
        findings.push(Finding::new(
            "DOC.SLOP",
            Severity::Major,
            format!("{} more banned phrase hits", slop_hits - capped_slop),
            "strip the remaining slop phrasing from README and docs",
        ));
    }
    if ph_hits > capped_ph {
        findings.push(Finding::new(
            "DOC.PLACEHOLDER",
            Severity::Minor,
            format!("{} more placeholder hits", ph_hits - capped_ph),
            "replace the remaining placeholders with the real state",
        ));
    }
}

fn check_naming(root: &Path, findings: &mut Vec<Finding>) {
    let src = root.join("src");
    if !src.is_dir() {
        return;
    }
    let re = Regex::new(r"^[a-z][a-z0-9_]*\.rs$").expect("snake case regex");
    let mut capped = 0usize;
    for f in walk(&src, SKIP_DIRS) {
        if f.extension().map(|e| e != "rs").unwrap_or(true) {
            continue;
        }
        // `src/bin/<name>.rs` names the binary, which may be hyphenated on purpose.
        if f.components().any(|c| c.as_os_str() == "bin") {
            continue;
        }
        let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if !re.is_match(&name) && capped < 10 {
            capped += 1;
            findings.push(
                Finding::new(
                    "DOC.NAMING",
                    Severity::Minor,
                    format!("source file `{name}` is not snake_case"),
                    "rename to snake_case (Rust module convention)",
                )
                .at(rel(&f, root), None),
            );
        }
    }
}

pub fn run(root: &Path, cfg: &Config) -> CategoryReport {
    let mut findings: Vec<Finding> = Vec::new();
    let Some(readme) = read_text(&root.join("README.md")) else {
        findings.push(
            Finding::new(
                "DOC.README",
                Severity::Blocker,
                "README.md is missing",
                "add a README with badges, a hero image, About, Quick start, Install, Stack, Requirements, Tests and License",
            )
            .at("README.md", None),
        );
        return CategoryReport::from_findings(NAME, findings, cfg.major_warn, "");
    };
    check_readme_structure(root, &readme, &mut findings);
    check_docs_presence(root, &mut findings);
    check_slop_and_text(root, &mut findings);
    check_naming(root, &mut findings);
    CategoryReport::from_findings(
        NAME,
        findings,
        cfg.major_warn,
        "README badges, hero image, required sections; docs present; no slop or placeholders",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("audit-agent-docs-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn local_images_skips_remote_badges() {
        let md = "[![CI](https://img.shields.io/badge/x)](https://x)\n<img src=\"docs/img/hero.png\" width=\"700\">\n![alt](docs/other.png)\n";
        assert_eq!(local_images(md), vec!["docs/img/hero.png", "docs/other.png"]);
    }

    #[test]
    fn slop_and_placeholder_are_caught() {
        let d = tmpdir("slop");
        fs::write(d.join("README.md"), "# x\n\nA seamless journey to unlock your potential.\n\nLorem ipsum TODO.\n")
            .unwrap();
        let mut f = Vec::new();
        check_slop_and_text(&d, &mut f);
        assert!(f.iter().filter(|x| x.code == "DOC.SLOP").count() >= 3, "{f:?}");
        assert!(f.iter().any(|x| x.code == "DOC.PLACEHOLDER"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_readme_is_blocker() {
        let d = tmpdir("noreadme");
        let cfg = Config::new();
        let cat = run(&d, &cfg);
        assert_eq!(cat.status, Status::Fail);
        assert!(cat.findings.iter().any(|x| x.code == "DOC.README"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn duplicate_paragraphs_flagged() {
        let d = tmpdir("dup");
        let para = "This paragraph is long enough to count as duplicated content in the audit because it has more than one hundred and twenty characters of prose.";
        fs::write(d.join("README.md"), format!("{para}\n\n{para}\n")).unwrap();
        let mut f = Vec::new();
        check_slop_and_text(&d, &mut f);
        assert!(f.iter().any(|x| x.code == "DOC.DUPLICATE"), "{f:?}");
        let _ = fs::remove_dir_all(&d);
    }
}

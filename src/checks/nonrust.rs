//! Category `nonrust`: non-Rust logic files. Thin install/demo glue and the Lobotomy Labs
//! plugin/dashboard shims are allowed; everything else with logic is suspect.

use crate::model::*;
use crate::util::*;
use regex::Regex;
use std::path::Path;
use std::sync::OnceLock;

const NAME: &str = "nonrust";

const EXTS: &[&str] =
    &["py", "pyw", "js", "mjs", "cjs", "ts", "tsx", "go", "rb", "sh", "bash", "zsh", "ps1", "pl", "php", "lua"];

/// Files that are UI shims embedded by the Lobotomy Labs plugin system (iframe only).
fn is_ui_shim(relf: &str) -> bool {
    let l = relf.to_ascii_lowercase();
    l.contains("hermes/") && (l.ends_with("plugin.js") || l.ends_with("/plugin.mjs") || l.ends_with("dist/index.js"))
}

/// Allowed glue: install*, demo*, smoke*, build-apk, fake-* shell/PS wrappers.
fn is_allowed_glue(name: &str, ext: &str) -> bool {
    if !matches!(ext, "sh" | "bash" | "zsh" | "ps1") {
        return false;
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^(install(-[a-z0-9]+)?|demo|smoke|build-apk|fake-[a-z0-9-]+)\.(sh|ps1)$").expect("glue regex")
    });
    re.is_match(name)
}

pub fn run(root: &Path, cfg: &Config) -> CategoryReport {
    let mut findings: Vec<Finding> = Vec::new();
    let mut glue: Vec<String> = Vec::new();
    let mut suspects = 0usize;
    let mut total = 0usize;
    for f in walk(root, SKIP_DIRS) {
        let Some(ext) = f.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let ext = ext.to_ascii_lowercase();
        if !EXTS.contains(&ext.as_str()) {
            continue;
        }
        let Some(text) = read_text(&f) else {
            continue;
        };
        total += 1;
        let relf = rel(&f, root);
        let lines = text.lines().count();
        let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if is_ui_shim(&relf) {
            if lines > 60 {
                findings.push(
                    Finding::new(
                        "NONRUST.UI_SHIM",
                        Severity::Minor,
                        format!("UI shim {relf} is {lines} lines (a thin shim is expected to stay <= 60)"),
                        "keep the Lobotomy Labs plugin/dashboard shim thin; move logic into the Rust hub",
                    )
                    .at(relf.clone(), None),
                );
            } else {
                findings.push(
                    Finding::new(
                        "NONRUST.UI_SHIM",
                        Severity::Info,
                        format!("UI shim exception: {relf} ({lines} lines, thin)"),
                        "no action: thin Lobotomy Labs UI shim",
                    )
                    .at(relf.clone(), None),
                );
            }
            if text.contains("fetch(") || text.contains("XMLHttpRequest") {
                findings.push(
                    Finding::new(
                        "NONRUST.UI_FETCH",
                        Severity::Minor,
                        format!("UI shim {relf} calls fetch/XHR directly instead of embedding the hub iframe"),
                        "route requests through the hub iframe; keep the shim to markup only",
                    )
                    .at(relf.clone(), None),
                );
            }
            continue;
        }
        if is_allowed_glue(&name, &ext) {
            glue.push(relf);
            continue;
        }
        suspects += 1;
        findings.push(
            Finding::new(
                "NONRUST.SUSPECT",
                Severity::Major,
                format!("non-Rust logic file ({ext}, {lines} lines) outside the allowed glue list"),
                "port it to Rust, or scope it as documented glue (install*, demo*, smoke*, build-apk*)",
            )
            .at(relf.clone(), None),
        );
    }
    if !glue.is_empty() {
        let shown: Vec<String> = glue.iter().take(8).cloned().collect();
        let more = if glue.len() > 8 { format!("\n... {} more", glue.len() - 8) } else { String::new() };
        findings.push(
            Finding::new(
                "NONRUST.GLUE",
                Severity::Info,
                format!("allowed glue scripts: {}", shown.join(", ")),
                "no action: thin install/demo wrappers",
            )
            .with_detail(format!("{}{more}", shown.join("\n"))),
        );
    }
    let ok = format!("{total} non-Rust file(s) checked; only allowed glue and thin UI shims ({suspects} suspect)");
    CategoryReport::from_findings(NAME, findings, cfg.major_warn, &ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glue_names_are_allowed() {
        assert!(is_allowed_glue("install.sh", "sh"));
        assert!(is_allowed_glue("install-stack.sh", "sh"));
        assert!(is_allowed_glue("demo.sh", "sh"));
        assert!(is_allowed_glue("smoke.sh", "sh"));
        assert!(is_allowed_glue("build-apk.sh", "sh"));
        assert!(is_allowed_glue("fake-hermes.sh", "sh"));
        assert!(!is_allowed_glue("deploy.sh", "sh"));
        assert!(!is_allowed_glue("install.sh", "py"));
        assert!(!is_allowed_glue("tools.py", "py"));
    }

    #[test]
    fn ui_shims_are_recognised() {
        assert!(is_ui_shim("hermes/desktop/plugin.js"));
        assert!(is_ui_shim("hermes/dashboard/dist/index.js"));
        assert!(!is_ui_shim("web/app.js"));
    }
}

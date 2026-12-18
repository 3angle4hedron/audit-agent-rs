//! Category `build`: Rust build gates (fmt, clippy, test, rustdoc, release build) and
//! static Rust logic checks (panicking stubs, injection smells, panic-path counts).

use crate::model::*;
use crate::util::*;
use regex::Regex;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const NAME: &str = "build";

pub fn run(root: &Path, cfg: &Config) -> CategoryReport {
    let pkgs = cargo_roots(root);
    if pkgs.is_empty() {
        return CategoryReport::skip(NAME, "no Cargo.toml; not a Rust crate");
    }
    let timeout = cfg.timeout();
    let mut findings: Vec<Finding> = Vec::new();
    for pkg in &pkgs {
        let pkg_rel = rel(pkg, root);
        static_scan(pkg, root, &mut findings);
        if cfg.fast {
            findings.push(
                Finding::new(
                    "BUILD.SKIPPED",
                    Severity::Info,
                    "cargo gates skipped (--fast); static Rust checks ran",
                    "drop --fast to run fmt, clippy, test, doc and the release build",
                )
                .at(pkg_rel.clone(), None),
            );
            continue;
        }
        let dir_at = if pkg_rel == "." { None } else { Some(pkg_rel.clone()) };
        if !cargo_gates(pkg, &pkg_rel, dir_at.as_deref(), cfg, timeout, &mut findings) {
            break;
        }
    }
    let ok = if cfg.fast {
        "static Rust checks clean (cargo gates skipped)"
    } else {
        "fmt, clippy, test, rustdoc and release build pass"
    };
    CategoryReport::from_findings(NAME, findings, cfg.major_warn, ok)
}

/// Cargo package roots: the root itself when it has Cargo.toml, else nested manifests
/// (for multi-crate projects with no workspace root).
fn cargo_roots(root: &Path) -> Vec<PathBuf> {
    if root.join("Cargo.toml").is_file() {
        return vec![root.to_path_buf()];
    }
    let mut out = Vec::new();
    find_manifests(root, 2, &mut out);
    out.sort();
    out
}

fn find_manifests(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let rd = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    for entry in rd.flatten() {
        let ft = match entry.file_type() {
            Ok(f) => f,
            Err(_) => continue,
        };
        if !ft.is_dir() {
            continue;
        }
        let path = entry.path();
        let name = entry.file_name();
        let ns = name.to_string_lossy();
        if SKIP_DIRS.contains(&ns.as_ref()) {
            continue;
        }
        if path.join("Cargo.toml").is_file() {
            out.push(path);
        } else if depth > 0 {
            find_manifests(&path, depth - 1, out);
        }
    }
}

/// Run the five cargo gates for one package. Returns false when cargo itself is missing.
fn cargo_gates(
    pkg: &Path,
    pkg_rel: &str,
    dir_at: Option<&str>,
    cfg: &Config,
    timeout: Duration,
    findings: &mut Vec<Finding>,
) -> bool {
    // 1. fmt
    match run_timeout("cargo", &["fmt", "--all", "--", "--check"], Some(pkg), &[], timeout) {
        Err(e) => {
            findings.push(nocargo(e, pkg_rel));
            return false;
        }
        Ok(out) => {
            if !out.ok() {
                if out.timed_out {
                    findings.push(timeout_finding("fmt", timeout, pkg_rel));
                } else {
                    let mut fixed = false;
                    if cfg.fix_safe {
                        let fix = run_timeout("cargo", &["fmt", "--all"], Some(pkg), &[], timeout);
                        if fix.map(|o| o.ok()).unwrap_or(false) {
                            fixed = true;
                            findings.push(
                                Finding::new(
                                    "BUILD.FMT_FIXED",
                                    Severity::Info,
                                    "cargo fmt --check failed; --fix-safe reformatted the tree",
                                    "commit the formatting changes",
                                )
                                .at(pkg_rel.to_string(), None),
                            );
                        }
                    }
                    if !fixed {
                        let (file, line, hunks) = parse_fmt(&out.combined());
                        let mut f = Finding::new(
                            "BUILD.FMT",
                            Severity::Blocker,
                            format!("cargo fmt --check failed ({hunks} diff hunk(s))"),
                            "run `cargo fmt --all` in the crate root",
                        )
                        .with_detail(out.brief(6));
                        if let Some(file) = file {
                            f = f.at(file, line);
                        } else if let Some(d) = dir_at {
                            f = f.at(d, None);
                        }
                        findings.push(f);
                    }
                }
            }
        }
    }

    // 2. clippy
    match run_timeout(
        "cargo",
        &["clippy", "--locked", "--all-targets", "--", "-D", "warnings"],
        Some(pkg),
        &[],
        timeout,
    ) {
        Err(e) => {
            findings.push(nocargo(e, pkg_rel));
            return false;
        }
        Ok(out) => {
            if !out.ok() {
                if out.timed_out {
                    findings.push(timeout_finding("clippy", timeout, pkg_rel));
                } else {
                    let (errors, file, line) = parse_error_locations(&out.combined(), "error");
                    let msg = if errors > 0 {
                        format!("cargo clippy -D warnings failed with {errors} error(s)")
                    } else {
                        format!(
                            "cargo clippy --locked failed (exit {}): {}",
                            exit_text(&out),
                            first_error_line(&out.combined())
                        )
                    };
                    findings.push(file_or_dir(
                        Finding::new(
                            "BUILD.CLIPPY",
                            Severity::Blocker,
                            msg,
                            "fix the lints (`cargo clippy --all-targets -- -D warnings`); `cargo clippy --fix` handles the machine-applicable ones",
                        )
                        .with_detail(out.brief(10)),
                        file,
                        line,
                        dir_at,
                    ));
                }
            }
        }
    }

    // 3. tests
    match run_timeout("cargo", &["test", "--locked"], Some(pkg), &[], timeout) {
        Err(e) => {
            findings.push(nocargo(e, pkg_rel));
            return false;
        }
        Ok(out) => {
            let t = parse_tests(&out.combined());
            findings.push(
                Finding::new(
                    "BUILD.TESTS",
                    Severity::Info,
                    format!(
                        "cargo test: {} passed, {} failed, {} ignored in {} suite(s)",
                        t.passed, t.failed, t.ignored, t.suites
                    ),
                    "report only; a failing suite is reported as a BUILD.TEST blocker",
                )
                .at(pkg_rel.to_string(), None),
            );
            if !out.ok() {
                if out.timed_out {
                    findings.push(timeout_finding("test", timeout, pkg_rel));
                } else {
                    let (file, line) = parse_test_failure(&out.combined());
                    let msg = format!(
                        "cargo test failed: {} passed, {} failed, {} ignored (exit {})",
                        t.passed,
                        t.failed,
                        t.ignored,
                        exit_text(&out)
                    );
                    findings.push(file_or_dir(
                        Finding::new(
                            "BUILD.TEST",
                            Severity::Blocker,
                            msg,
                            "run `cargo test --locked` and fix the failing tests",
                        )
                        .with_detail(out.brief(10)),
                        file,
                        line,
                        dir_at,
                    ));
                }
            }
        }
    }

    // 4. rustdoc
    match run_timeout(
        "cargo",
        &["doc", "--locked", "--no-deps", "--document-private-items"],
        Some(pkg),
        &[("RUSTDOCFLAGS", "-D warnings")],
        timeout,
    ) {
        Err(e) => {
            findings.push(nocargo(e, pkg_rel));
            return false;
        }
        Ok(out) => {
            if !out.ok() {
                if out.timed_out {
                    findings.push(timeout_finding("doc", timeout, pkg_rel));
                } else {
                    let (errors, file, line) = parse_error_locations(&out.combined(), "error");
                    let msg = if errors > 0 {
                        format!("cargo doc with RUSTDOCFLAGS=-D warnings failed with {errors} error(s)")
                    } else {
                        format!(
                            "cargo doc --locked failed (exit {}): {}",
                            exit_text(&out),
                            first_error_line(&out.combined())
                        )
                    };
                    findings.push(file_or_dir(
                        Finding::new(
                            "BUILD.DOC",
                            Severity::Blocker,
                            msg,
                            "fix the broken intra-doc links or doc warnings (`cargo doc --no-deps --document-private-items`)",
                        )
                        .with_detail(out.brief(8)),
                        file,
                        line,
                        dir_at,
                    ));
                }
            }
        }
    }

    // 5. release build
    match run_timeout("cargo", &["build", "--release", "--locked"], Some(pkg), &[], timeout) {
        Err(e) => {
            findings.push(nocargo(e, pkg_rel));
            return false;
        }
        Ok(out) => {
            if !out.ok() {
                if out.timed_out {
                    findings.push(timeout_finding("release build", timeout, pkg_rel));
                } else {
                    let (errors, file, line) = parse_error_locations(&out.combined(), "error");
                    let msg = format!(
                        "cargo build --release --locked failed ({} error line(s)): {}",
                        errors.max(1),
                        first_error_line(&out.combined())
                    );
                    findings.push(file_or_dir(
                        Finding::new(
                            "BUILD.RELEASE",
                            Severity::Blocker,
                            msg,
                            "run `cargo build --release --locked` and fix the compile error",
                        )
                        .with_detail(out.brief(8)),
                        file,
                        line,
                        dir_at,
                    ));
                }
            }
        }
    }
    true
}

fn nocargo(e: std::io::Error, pkg_rel: &str) -> Finding {
    Finding::new(
        "BUILD.NOCARGO",
        Severity::Minor,
        format!("could not run cargo: {e}"),
        "install Rust (https://rustup.rs) or use --fast to skip the cargo gates",
    )
    .at(pkg_rel.to_string(), None)
}

fn timeout_finding(gate: &str, timeout: Duration, pkg_rel: &str) -> Finding {
    Finding::new(
        "BUILD.TIMEOUT",
        Severity::Blocker,
        format!("cargo {gate} timed out after {}s", timeout.as_secs()),
        "raise --timeout or investigate the hang",
    )
    .at(pkg_rel.to_string(), None)
}

fn file_or_dir(f: Finding, file: Option<String>, line: Option<u32>, dir_at: Option<&str>) -> Finding {
    if let Some(file) = file {
        f.at(file, line)
    } else if let Some(d) = dir_at {
        f.at(d.to_string(), None)
    } else {
        f
    }
}

fn exit_text(out: &CmdOut) -> String {
    match out.code {
        Some(c) => c.to_string(),
        None => "signal".to_string(),
    }
}

// ---------------------------------------------------------------------------
// parsers (pure, unit-tested)

/// Sum of libtest result lines: `test result: ok. 3 passed; 0 failed; 0 ignored; ...`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TestCounts {
    pub passed: usize,
    pub failed: usize,
    pub ignored: usize,
    pub suites: usize,
}

pub fn parse_tests(out: &str) -> TestCounts {
    let re = Regex::new(
        r"test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out",
    )
    .expect("test result regex");
    let mut t = TestCounts::default();
    for c in re.captures_iter(out) {
        t.passed += c[1].parse().unwrap_or(0);
        t.failed += c[2].parse().unwrap_or(0);
        t.ignored += c[3].parse().unwrap_or(0);
        t.suites += 1;
    }
    t
}

/// First rustfmt diff location and the number of diff hunks.
/// Handles both header styles:
///   `Diff in /path/src/lib.rs at line 3:`  and  `Diff in /path/src/lib.rs:46:`
pub fn parse_fmt(out: &str) -> (Option<String>, Option<u32>, usize) {
    let re = Regex::new(r"Diff in ([^\n]+?)(?::(\d+)| at line (\d+)):").expect("fmt regex");
    let mut hunks = 0usize;
    let mut first: Option<(String, Option<u32>)> = None;
    for c in re.captures_iter(out) {
        hunks += 1;
        if first.is_none() {
            let line = c.get(2).or_else(|| c.get(3)).and_then(|m| m.as_str().parse().ok());
            first = Some((c[1].trim().to_string(), line));
        }
    }
    match first {
        Some((f, l)) => (Some(f), l, hunks),
        None => (None, None, hunks),
    }
}

/// Count `error` lines and take the first `--> file:line:col` location.
pub fn parse_error_locations(out: &str, level: &str) -> (usize, Option<String>, Option<u32>) {
    let err_re = match level {
        "error" => Regex::new(r"(?m)^error(?:\[E\d+\])?: ").expect("error regex"),
        _ => Regex::new(r"(?m)^warning(?:\[[^\]]+\])?: ").expect("warning regex"),
    };
    let errors = err_re.find_iter(out).count();
    let loc_re = Regex::new(r"(?m)^\s*-->\s+([^\s:]+):(\d+):\d+").expect("location regex");
    let mut file = None;
    let mut line = None;
    for c in loc_re.captures_iter(out) {
        if file.is_none() {
            file = Some(c[1].to_string());
            line = c[2].parse().ok();
        }
    }
    (errors, file, line)
}

/// First `error: ...` message, falling back to the first non-empty line.
pub fn first_error_line(out: &str) -> String {
    let re = Regex::new(r"(?m)^error(?:\[[^\]]+\])?: (.+)$").expect("error line regex");
    if let Some(c) = re.captures(out) {
        return truncate_chars(c[1].trim(), 160);
    }
    let re2 = Regex::new(r"(?m)^error: (.+)$").expect("error line regex");
    if let Some(c) = re2.captures(out) {
        return truncate_chars(c[1].trim(), 160);
    }
    let first = out.lines().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or("(no output)");
    truncate_chars(first, 160)
}

/// First panic location (`panicked at src/x.rs:12:5`) plus the message when present.
pub fn parse_test_failure(out: &str) -> (Option<String>, Option<u32>) {
    let re = Regex::new(r#"panicked at[^\n]*?([^\s:'"]+\.rs):(\d+):\d+"#).expect("panic regex");
    if let Some(c) = re.captures(out) {
        return (Some(c[1].to_string()), c[2].parse().ok());
    }
    let re2 = Regex::new(r#"([^\s:'"]+\.rs):(\d+):\d+"#).expect("loc regex");
    if let Some(c) = re2.captures(out) {
        return (Some(c[1].to_string()), c[2].parse().ok());
    }
    (None, None)
}

// ---------------------------------------------------------------------------
// static Rust checks

fn is_test_path(relf: &str) -> bool {
    let l = relf.to_ascii_lowercase();
    l.contains("/tests/")
        || l.starts_with("tests/")
        || l.ends_with("_test.rs")
        || l.ends_with("tests.rs")
        || l.contains("/examples/")
        || l.contains("/benches/")
        || l.contains("/fixtures/")
        || l.contains("/testdata/")
}

fn static_scan(pkg: &Path, root: &Path, out: &mut Vec<Finding>) {
    let src = pkg.join("src");
    if !src.is_dir() {
        return;
    }
    let files: Vec<PathBuf> =
        walk(&src, SKIP_DIRS).into_iter().filter(|p| p.extension().map(|e| e == "rs").unwrap_or(false)).collect();
    let re_todo = Regex::new(r"\b(todo!|unimplemented!)\s*\(").expect("todo regex");
    let re_unreach = Regex::new(r"\bunreachable!\s*\(").expect("unreachable regex");
    let re_unwrap = Regex::new(r"\.unwrap\(\)").expect("unwrap regex");
    let re_expect = Regex::new(r"\.expect\(").expect("expect regex");
    let re_panic = Regex::new(r"\bpanic!\s*\(").expect("panic regex");
    let re_unsafe = Regex::new(r"\bunsafe\s*(\{|fn\b|impl\b|trait\b)").expect("unsafe regex");
    let re_cmd = Regex::new(r"Command::new\(").expect("command regex");
    let re_shell = Regex::new(r#"Command::new\(\s*"(sh|bash|zsh|cmd|powershell|pwsh)"\s*\)"#).expect("shell regex");

    let mut todo_hits: Vec<(String, u32, &'static str)> = Vec::new();
    let mut unreach_hits: Vec<(String, u32)> = Vec::new();
    let mut panics: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    let mut unsafe_hits: Vec<(String, u32)> = Vec::new();
    let mut inject_hits: Vec<(String, u32, bool)> = Vec::new();
    let mut shell_hits: Vec<(String, u32, bool)> = Vec::new();

    for file in &files {
        let Some(text) = read_text(file) else {
            continue;
        };
        let relf = rel(file, root);
        let is_test = is_test_path(&relf);

        for m in re_todo.find_iter(&text) {
            let kind =
                if m.as_str().starts_with("todo") { concat!("todo", "!()") } else { concat!("unimplemented", "!()") };
            todo_hits.push((relf.clone(), line_of(&text, m.start()), kind));
        }
        for m in re_unreach.find_iter(&text) {
            unreach_hits.push((relf.clone(), line_of(&text, m.start())));
        }
        let u = re_unwrap.find_iter(&text).count();
        let e = re_expect.find_iter(&text).count();
        let p = re_panic.find_iter(&text).count();
        if u + e + p > 0 {
            panics.insert(relf.clone(), (u, e, p));
        }
        for m in re_unsafe.find_iter(&text) {
            unsafe_hits.push((relf.clone(), line_of(&text, m.start())));
        }
        for m in re_cmd.find_iter(&text) {
            let window: String = text[m.start()..].chars().take(320).collect();
            if window.contains(".arg(") && window.contains("format!(") {
                inject_hits.push((relf.clone(), line_of(&text, m.start()), is_test));
            }
        }
        for m in re_shell.find_iter(&text) {
            let window: String = text[m.start()..].chars().take(320).collect();
            shell_hits.push((relf.clone(), line_of(&text, m.start()), window.contains("format!(")));
        }
    }

    const CAP: usize = 20;
    for (i, (file, line, kind)) in todo_hits.iter().enumerate() {
        if i < CAP {
            out.push(
                Finding::new(
                    "BUILD.TODO",
                    Severity::Major,
                    format!("`{kind}` stub left in source"),
                    "implement it or return a typed error; do not ship panicking stubs",
                )
                .at(file.clone(), Some(*line)),
            );
        }
    }
    if todo_hits.len() > CAP {
        out.push(Finding::new(
            "BUILD.TODO",
            Severity::Major,
            format!("{} more todo!/unimplemented! stubs in src", todo_hits.len() - CAP),
            "remove all panicking stubs before release",
        ));
    }
    for (i, (file, line)) in unreach_hits.iter().enumerate() {
        if i < 10 {
            out.push(
                Finding::new(
                    "BUILD.UNREACHABLE",
                    Severity::Minor,
                    "the unreachable! macro panics if the state is reachable after all",
                    "return an error instead of panicking",
                )
                .at(file.clone(), Some(*line)),
            );
        }
    }

    if !panics.is_empty() {
        let (mut tu, mut te, mut tp) = (0usize, 0usize, 0usize);
        let mut ranked: Vec<(&String, &(usize, usize, usize))> = panics.iter().collect();
        ranked.sort_by_key(|a| std::cmp::Reverse(a.1 .0 + a.1 .1 + a.1 .2));
        for (_, (u, e, p)) in &ranked {
            tu += u;
            te += e;
            tp += p;
        }
        let top: Vec<String> =
            ranked.iter().take(3).map(|(f, (u, e, p))| format!("{f}: unwrap {u}, expect {e}, panic {p}")).collect();
        out.push(
            Finding::new(
                "BUILD.PANICS",
                Severity::Info,
                format!("panic paths in src: unwrap() {tu}, expect() {te}, panic!() {tp} (report only, never fails)"),
                "replace unwrap()/expect() on external input with error handling",
            )
            .with_detail(top.join("\n")),
        );
    }
    if !unsafe_hits.is_empty() {
        let files_with: Vec<String> = {
            let mut names: Vec<String> = unsafe_hits.iter().map(|(f, _)| f.clone()).collect();
            names.sort();
            names.dedup();
            names
        };
        out.push(
            Finding::new(
                "BUILD.UNSAFE",
                Severity::Info,
                format!("unsafe blocks/items: {} in {} file(s)", unsafe_hits.len(), files_with.len()),
                "keep unsafe minimal and document each invariant it relies on",
            )
            .with_detail(files_with.iter().take(3).cloned().collect::<Vec<_>>().join("\n")),
        );
    }
    for (file, line, is_test) in &inject_hits {
        let sev = if *is_test { Severity::Minor } else { Severity::Major };
        out.push(
            Finding::new(
                "BUILD.INJECTION",
                sev,
                "Command args built with format! can splice untrusted input into one argument",
                "build args as separate OsString values, or validate before building the command",
            )
            .at(file.clone(), Some(*line)),
        );
    }
    for (file, line, interp) in &shell_hits {
        if *interp {
            out.push(
                Finding::new(
                    "BUILD.SHELL_INTERP",
                    Severity::Major,
                    "shell invoked with interpolated input (sh -c + format!)",
                    "pass fixed args to the binary instead of a formatted shell command",
                )
                .at(file.clone(), Some(*line)),
            );
        } else {
            out.push(
                Finding::new(
                    "BUILD.SHELL",
                    Severity::Minor,
                    "shell invocation via Command::new(\"sh\")",
                    "run the program directly; keep shell only for fixed, trusted scripts",
                )
                .at(file.clone(), Some(*line)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_test_result_lines() {
        let out = "running 2 tests\ntest a ... ok\ntest b ... ok\n\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n\nrunning 1 test\ntest c ... FAILED\n\ntest result: FAILED. 0 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
        let t = parse_tests(out);
        assert_eq!(t.passed, 2);
        assert_eq!(t.failed, 1);
        assert_eq!(t.ignored, 1);
        assert_eq!(t.suites, 2);
    }

    #[test]
    fn parses_fmt_diff_headers() {
        let out = "Diff in /tmp/src/main.rs at line 3:\n some\nDiff in /tmp/src/lib.rs at line 9:\n more\n";
        let (file, line, hunks) = parse_fmt(out);
        assert_eq!(file.as_deref(), Some("/tmp/src/main.rs"));
        assert_eq!(line, Some(3));
        assert_eq!(hunks, 2);
        let alt = "Diff in /tmp/src/lib.rs:46:\n body\nDiff in /tmp/src/other.rs:7:\n x\n";
        let (file, line, hunks) = parse_fmt(alt);
        assert_eq!(file.as_deref(), Some("/tmp/src/lib.rs"));
        assert_eq!(line, Some(46));
        assert_eq!(hunks, 2);
    }

    #[test]
    fn parses_clippy_errors_and_locations() {
        let out = "error: this expression creates a reference which is immediately dereferenced by the compiler\n --> src/main.rs:12:9\nerror: could not compile `x` (bin \"x\") due to 1 previous error\n";
        let (n, file, line) = parse_error_locations(out, "error");
        assert_eq!(n, 2);
        assert_eq!(file.as_deref(), Some("src/main.rs"));
        assert_eq!(line, Some(12));
        assert!(first_error_line(out).starts_with("this expression"));
    }

    #[test]
    fn parses_panic_location() {
        let out = "thread 't' panicked at src/util.rs:42:5:\nassertion failed\n";
        let (file, line) = parse_test_failure(out);
        assert_eq!(file.as_deref(), Some("src/util.rs"));
        assert_eq!(line, Some(42));
    }

    #[test]
    fn test_paths_are_recognised() {
        assert!(is_test_path("crates/x/tests/cli.rs"));
        assert!(is_test_path("src/parse_test.rs"));
        assert!(!is_test_path("src/main.rs"));
    }
}

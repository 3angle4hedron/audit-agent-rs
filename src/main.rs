//! CLI entry point for audit-agent.

use audit_agent::engine;
use audit_agent::model::*;
use audit_agent::report;
use audit_agent::stack::{self, StackOpts};
use audit_agent::taste;
use audit_agent::util::unix_now;
use clap::{Parser, Subcommand};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser, Debug)]
#[command(
    name = "audit-agent",
    version,
    about = "Rust QA, bug and audit agent: build gates, secret/privacy scan, docs, git/CI hygiene, stack contracts and optional free-LLM taste review"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Audit repos: cargo gates, non-Rust logic, secrets, license, git/CI, docs, taste
    Scan {
        /// Repo paths (default: $AUDIT_AGENT_PATHS, then ~/.config/audit-agent/repos.txt, then .)
        #[arg(value_name = "PATH")]
        paths: Vec<PathBuf>,
        /// Machine-readable JSON on stdout
        #[arg(long)]
        json: bool,
        /// Write a markdown report to this file
        #[arg(long, value_name = "FILE")]
        report: Option<PathBuf>,
        /// Comma-separated categories: build,nonrust,secrets,license,git,docs,taste
        #[arg(long, value_name = "LIST")]
        category: Option<String>,
        /// Skip the cargo gates (fmt, clippy, test, doc, release build)
        #[arg(long)]
        fast: bool,
        /// Apply the only safe autofix: `cargo fmt --all` where the format gate fails
        #[arg(long)]
        fix_safe: bool,
        /// Also run the stack contract checks and add a stack row
        #[arg(long)]
        stack: bool,
        /// Add the optional free-LLM taste review per repo
        #[arg(long)]
        llm: bool,
        /// Treat major findings as warnings (they still lower the score)
        #[arg(long)]
        major_warn: bool,
        /// Per-command timeout in seconds for cargo gates and CLI probes
        #[arg(long, default_value_t = 300)]
        timeout: u64,
        /// Repos scanned in parallel
        #[arg(long, default_value_t = 4)]
        jobs: usize,
    },
    /// Audit a single repo
    Repo {
        path: PathBuf,
        #[arg(long)]
        json: bool,
        #[arg(long, value_name = "FILE")]
        report: Option<PathBuf>,
        #[arg(long, value_name = "LIST")]
        category: Option<String>,
        #[arg(long)]
        fast: bool,
        #[arg(long)]
        fix_safe: bool,
        #[arg(long)]
        llm: bool,
        #[arg(long)]
        major_warn: bool,
        #[arg(long, default_value_t = 300)]
        timeout: u64,
    },
    /// Check the local stack: binaries, subcommands, hub endpoints, systemd user units
    Stack {
        #[arg(long)]
        json: bool,
        #[arg(long, value_name = "FILE")]
        report: Option<PathBuf>,
    },
    /// Docs/taste review; --llm adds the free-LLM review (OVHcloud keyless, then free-council)
    Taste {
        /// Repo paths (default: $AUDIT_AGENT_PATHS, then ~/.config/audit-agent/repos.txt, then .)
        #[arg(value_name = "PATH")]
        paths: Vec<PathBuf>,
        #[arg(long)]
        llm: bool,
        #[arg(long)]
        json: bool,
        #[arg(long, value_name = "FILE")]
        report: Option<PathBuf>,
        #[arg(long)]
        major_warn: bool,
        #[arg(long, default_value_t = 300)]
        timeout: u64,
    },
}

fn parse_categories(raw: &Option<String>) -> Result<Option<Vec<String>>, String> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let mut cats = Vec::new();
    for part in raw.split(',') {
        let c = part.trim().to_ascii_lowercase();
        if c.is_empty() {
            continue;
        }
        if !audit_agent::checks::REPO_CATEGORIES.contains(&c.as_str()) {
            return Err(format!(
                "unknown category `{c}`; choose from: {}",
                audit_agent::checks::REPO_CATEGORIES.join(", ")
            ));
        }
        cats.push(c);
    }
    if cats.is_empty() {
        Ok(None)
    } else {
        Ok(Some(cats))
    }
}

fn write_report_file(path: &Path, reports: &[RepoReport], title: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
    }
    let md = report::markdown_report(reports, title, unix_now());
    fs::write(path, md).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Print the report (human or JSON), optionally write markdown, return the exit code.
fn finish(reports: &[RepoReport], json: bool, report_path: Option<&PathBuf>, title: &str) -> Result<u8, String> {
    if json {
        println!("{}", report::json_report(reports));
    } else {
        print!("{}", report::human_report(reports, title));
    }
    if let Some(p) = report_path {
        write_report_file(p, reports, title)?;
        eprintln!("report written: {}", p.display());
    }
    let failed = reports.iter().any(|r| !r.passed);
    Ok(u8::from(failed))
}

fn run(cli: Cli) -> Result<u8, String> {
    match cli.cmd {
        Cmd::Scan {
            paths,
            json,
            report,
            category,
            fast,
            fix_safe,
            stack: with_stack,
            llm,
            major_warn,
            timeout,
            jobs,
        } => {
            let cfg = Config {
                fast,
                fix_safe,
                major_warn,
                llm,
                timeout_secs: timeout,
                jobs,
                categories: parse_categories(&category)?,
            };
            let paths = if paths.is_empty() { engine::default_paths() } else { paths };
            let mut reports = engine::scan_paths(&paths, &cfg);
            if with_stack {
                reports.push(stack::run(&StackOpts::from_env(), &cfg));
            }
            finish(&reports, json, report.as_ref(), "scan report")
        }
        Cmd::Repo { path, json, report, category, fast, fix_safe, llm, major_warn, timeout } => {
            let cfg = Config {
                fast,
                fix_safe,
                major_warn,
                llm,
                timeout_secs: timeout,
                jobs: 1,
                categories: parse_categories(&category)?,
            };
            let reports = engine::scan_paths(std::slice::from_ref(&path), &cfg);
            finish(&reports, json, report.as_ref(), "repo report")
        }
        Cmd::Stack { json, report } => {
            let cfg = Config::new();
            let reports = vec![stack::run(&StackOpts::from_env(), &cfg)];
            finish(&reports, json, report.as_ref(), "stack report")
        }
        Cmd::Taste { paths, llm, json, report, major_warn, timeout } => {
            let _ = timeout;
            let paths = if paths.is_empty() { engine::default_paths() } else { paths };
            let docs_cfg =
                Config { fast: true, major_warn, jobs: 4, categories: Some(vec!["docs".to_string()]), ..Config::new() };
            let mut reports = engine::scan_paths(&paths, &docs_cfg);
            if llm {
                let mut inputs = Vec::new();
                let mut names: Vec<String> = Vec::new();
                let mut roots_txt: Vec<String> = Vec::new();
                for p in &paths {
                    let root = fs::canonicalize(p).unwrap_or_else(|_| p.clone());
                    let name = root
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| root.display().to_string());
                    inputs.push(taste::input_for(&root, &name));
                    names.push(name);
                    roots_txt.push(root.display().to_string());
                }
                let joined: String = names.join("+");
                let llm_cfg = Config { llm: true, major_warn, ..Config::new() };
                let cat = taste::category_for(inputs, &llm_cfg, &format!("taste-{joined}"));
                let mut rep = RepoReport {
                    name: format!("taste {}", joined),
                    path: roots_txt.join(", "),
                    kind: "taste".to_string(),
                    score: 0,
                    passed: true,
                    categories: vec![cat],
                    counts: Counts::default(),
                    notes: Vec::new(),
                };
                rep.finalize(major_warn);
                reports.push(rep);
            }
            finish(&reports, json, report.as_ref(), "taste report")
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("audit-agent: {e}");
            ExitCode::from(2)
        }
    }
}

//! Stack contracts: installed binaries answer --version/--help, the hub binaries'
//! subcommands exit 0, HTTP health endpoints answer, the free-council token page is
//! gated, and the systemd user units are active.

use crate::model::*;
use crate::util::*;
use std::time::Duration;

const NAME: &str = "stack";

pub const BINARIES: &[&str] = &[
    "hermes-powerkit",
    "littlebit",
    "lobby",
    "lobby-hub",
    "free-council",
    "hermes-tui",
    "research-worker",
    "audit-agent",
];

/// Subcommands that must exit 0 on the installed stack.
pub const SUBCOMMANDS: &[(&str, &[&str])] = &[
    ("littlebit", &["packs", "verify"]),
    ("hermes-powerkit", &["verify-models"]),
    ("hermes-powerkit", &["doctor"]),
    ("hermes-powerkit", &["tokens", "status"]),
];

pub const UNITS: &[&str] = &["powerkit-hub", "lobby-hub", "free-council-serve", "researcher-loop.timer"];

/// Endpoints and token for the HTTP checks; overridable from the environment.
#[derive(Debug, Clone)]
pub struct StackOpts {
    pub powerkit_hub: String,
    pub lobby_hub: String,
    pub free_council: String,
    pub free_council_token: Option<String>,
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_string())
}

impl StackOpts {
    pub fn from_env() -> Self {
        StackOpts {
            powerkit_hub: env_or("AUDIT_POWERKIT_HUB", "http://127.0.0.1:8788"),
            lobby_hub: env_or("AUDIT_LOBBY_HUB", "http://127.0.0.1:8790"),
            free_council: env_or("AUDIT_FREE_COUNCIL", "http://127.0.0.1:37905"),
            free_council_token: std::env::var("AUDIT_FREE_COUNCIL_TOKEN")
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
        }
    }
}

impl Default for StackOpts {
    fn default() -> Self {
        StackOpts::from_env()
    }
}

#[derive(Debug, Clone)]
pub struct HttpCheck {
    pub ok: bool,
    pub status: u16,
    pub body: String,
    pub error: String,
}

/// GET a URL and treat only 2xx as ok; HTTP errors are reported with their status.
pub fn http_get(url: &str, timeout: Duration) -> HttpCheck {
    match ureq::get(url).timeout(timeout).call() {
        Ok(resp) => {
            let status = resp.status();
            let body = resp.into_string().unwrap_or_default();
            HttpCheck { ok: (200..300).contains(&status), status, body, error: String::new() }
        }
        Err(ureq::Error::Status(code, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            HttpCheck { ok: false, status: code, body, error: format!("HTTP {code}") }
        }
        Err(e) => HttpCheck { ok: false, status: 0, body: String::new(), error: e.to_string() },
    }
}

fn snippet(body: &str) -> String {
    let one: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&one, 80)
}

fn check_binaries(findings: &mut Vec<Finding>) {
    for bin in BINARIES {
        let found = which(bin).or_else(|| if *bin == "audit-agent" { std::env::current_exe().ok() } else { None });
        let Some(path) = found else {
            findings.push(Finding::new(
                "STACK.BIN",
                Severity::Blocker,
                format!("binary `{bin}` not found on PATH"),
                format!("install it (install.sh in its repo) so ~/.local/bin/{bin} exists"),
            ));
            continue;
        };
        let prog = path.to_string_lossy().to_string();
        let version = run_timeout(&prog, &["--version"], None, &[], Duration::from_secs(10));
        let help = run_timeout(&prog, &["--help"], None, &[], Duration::from_secs(10));
        match (&version, &help) {
            (Ok(v), Ok(h)) if v.ok() && h.ok() => findings.push(Finding::new(
                "STACK.BIN",
                Severity::Info,
                format!("{bin} --version: {}", v.stdout.trim().lines().next().unwrap_or("(no output)")),
                "no action",
            )),
            (Ok(v), _) if !v.ok() => findings.push(Finding::new(
                "STACK.BIN",
                Severity::Blocker,
                format!(
                    "{bin} --version failed (exit {}): {}",
                    v.code.map(|c| c.to_string()).unwrap_or_else(|| "signal".into()),
                    first_line(&v.combined())
                ),
                format!("reinstall {bin}; `--version` must exit 0"),
            )),
            (_, Ok(h)) if !h.ok() => findings.push(Finding::new(
                "STACK.BIN",
                Severity::Blocker,
                format!(
                    "{bin} --help failed (exit {}): {}",
                    h.code.map(|c| c.to_string()).unwrap_or_else(|| "signal".into()),
                    first_line(&h.combined())
                ),
                format!("reinstall {bin}; `--help` must exit 0"),
            )),
            (Err(e), _) | (_, Err(e)) => findings.push(Finding::new(
                "STACK.BIN",
                Severity::Blocker,
                format!("could not execute {bin} at {}: {e}", path.display()),
                format!("reinstall {bin} (check the file is executable)"),
            )),
            _ => {}
        }
    }
}

fn check_subcommands(findings: &mut Vec<Finding>) {
    for (bin, args) in SUBCOMMANDS {
        let Some(path) = which(bin) else {
            continue; // the missing binary is already a STACK.BIN blocker
        };
        let prog = path.to_string_lossy().to_string();
        let label = format!("{bin} {}", args.join(" "));
        match run_timeout(&prog, args, None, &[], Duration::from_secs(60)) {
            Ok(o) if o.ok() => {
                findings.push(Finding::new("STACK.CMD", Severity::Info, format!("{label} exit 0"), "no action"))
            }
            Ok(o) if o.timed_out => findings.push(Finding::new(
                "STACK.CMD",
                Severity::Blocker,
                format!("{label} timed out after 60s"),
                "investigate the hang or run the subcommand by hand",
            )),
            Ok(o) => findings.push(Finding::new(
                "STACK.CMD",
                Severity::Blocker,
                format!(
                    "{label} exited {}: {}",
                    o.code.map(|c| c.to_string()).unwrap_or_else(|| "signal".into()),
                    first_line(&o.combined())
                ),
                format!("run `{label}` and fix the failure; it must exit 0"),
            )),
            Err(e) => findings.push(Finding::new(
                "STACK.CMD",
                Severity::Blocker,
                format!("could not run `{label}`: {e}"),
                format!("reinstall {bin}"),
            )),
        }
    }
}

fn check_http(opts: &StackOpts, findings: &mut Vec<Finding>) {
    let hubs: [(&str, &str); 2] = [("powerkit-hub", &opts.powerkit_hub), ("lobby-hub", &opts.lobby_hub)];
    for (name, base) in hubs {
        let url = format!("{}/health", base.trim_end_matches('/'));
        let c = http_get(&url, Duration::from_secs(5));
        if c.ok {
            findings.push(Finding::new(
                "STACK.HTTP",
                Severity::Info,
                format!("{name} GET /health 200: {}", snippet(&c.body)),
                "no action",
            ));
        } else {
            let why = if c.status > 0 { format!("HTTP {}", c.status) } else { c.error.clone() };
            findings.push(Finding::new(
                "STACK.HTTP",
                Severity::Blocker,
                format!("{name} GET {url} failed: {why}"),
                format!(
                    "start {name} (`systemctl --user start {name}`) or set AUDIT_{}_HUB",
                    name.replace('-', "_").to_uppercase()
                ),
            ));
        }
    }

    let base = opts.free_council.trim_end_matches('/');
    let root = http_get(&format!("{base}/"), Duration::from_secs(5));
    if root.status == 0 || root.status >= 500 {
        let why = if root.status > 0 { format!("HTTP {}", root.status) } else { root.error.clone() };
        findings.push(Finding::new(
            "STACK.HTTP",
            Severity::Blocker,
            format!("free-council-serve not answering on {base}/: {why}"),
            "start free-council-serve (`systemctl --user start free-council-serve`) or set AUDIT_FREE_COUNCIL",
        ));
        return;
    }
    // An invalid token must never return 200 from the token page.
    let probe = http_get(&format!("{base}/t/audit-agent-invalid-token"), Duration::from_secs(5));
    if probe.status == 200 {
        findings.push(Finding::new(
            "STACK.TOKEN",
            Severity::Blocker,
            "free-council token page returned 200 for an invalid token",
            "the page must be token-gated; check the serve handler",
        ));
    }
    match &opts.free_council_token {
        Some(tok) => {
            let page = http_get(&format!("{base}/t/{tok}"), Duration::from_secs(5));
            if page.ok {
                findings.push(Finding::new(
                    "STACK.HTTP",
                    Severity::Info,
                    format!(
                        "free-council token page 200 ({} bytes); invalid token rejected (HTTP {})",
                        page.body.len(),
                        probe.status
                    ),
                    "no action",
                ));
            } else {
                findings.push(Finding::new(
                    "STACK.HTTP",
                    Severity::Blocker,
                    format!("free-council token page /t/<token> returned HTTP {}", page.status),
                    "check --token in the free-council-serve unit and AUDIT_FREE_COUNCIL_TOKEN",
                ));
            }
        }
        None => findings.push(Finding::new(
            "STACK.HTTP",
            Severity::Info,
            format!(
                "free-council-serve answers on {base}/ (HTTP {}); token gate rejects an invalid token (HTTP {}); set AUDIT_FREE_COUNCIL_TOKEN to verify the page body",
                root.status, probe.status
            ),
            "export AUDIT_FREE_COUNCIL_TOKEN=<token from the serve unit> to verify /t/<token>",
        )),
    }
}

fn check_units(findings: &mut Vec<Finding>) {
    let Some(systemctl) = which("systemctl") else {
        findings.push(Finding::new(
            "STACK.UNIT",
            Severity::Blocker,
            "systemctl not found; cannot verify the user units",
            "run `audit-agent stack` on the host that runs the systemd user units",
        ));
        return;
    };
    let prog = systemctl.to_string_lossy().to_string();
    for unit in UNITS {
        match run_timeout(&prog, &["--user", "is-active", unit], None, &[], Duration::from_secs(10)) {
            Ok(o) => {
                let state = o.stdout.trim().to_string();
                if state == "active" {
                    findings.push(Finding::new("STACK.UNIT", Severity::Info, format!("{unit}: active"), "no action"));
                } else {
                    findings.push(Finding::new(
                        "STACK.UNIT",
                        Severity::Blocker,
                        format!(
                            "{unit} is {}",
                            if state.is_empty() {
                                format!("not active (exit {})", o.code.unwrap_or(-1))
                            } else {
                                state
                            }
                        ),
                        format!("systemctl --user start {unit} && systemctl --user enable {unit}"),
                    ));
                }
            }
            Err(e) => findings.push(Finding::new(
                "STACK.UNIT",
                Severity::Blocker,
                format!("could not run systemctl: {e}"),
                "check that systemctl is installed and a user session bus is available",
            )),
        }
    }
}

pub fn run(opts: &StackOpts, cfg: &Config) -> RepoReport {
    let mut findings: Vec<Finding> = Vec::new();
    check_binaries(&mut findings);
    check_subcommands(&mut findings);
    check_http(opts, &mut findings);
    check_units(&mut findings);
    let mut report = RepoReport {
        name: "stack".to_string(),
        path: "local stack".to_string(),
        kind: "stack".to_string(),
        score: 0,
        passed: true,
        categories: vec![CategoryReport::from_findings(
            NAME,
            findings,
            cfg.major_warn,
            "all binaries, subcommands, endpoints and units healthy",
        )],
        counts: Counts::default(),
        notes: Vec::new(),
    };
    report.finalize(cfg.major_warn);
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// One-shot HTTP mock: answers one request with the given status and body.
    fn mock_server(status: &'static str, body: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn http_get_reads_ok_and_error() {
        let base = mock_server("200 OK", "ok");
        let c = http_get(&format!("{base}/health"), Duration::from_secs(3));
        assert!(c.ok);
        assert_eq!(c.status, 200);
        assert_eq!(c.body, "ok");

        let base = mock_server("500 Internal Server Error", "boom");
        let c = http_get(&format!("{base}/health"), Duration::from_secs(3));
        assert!(!c.ok);
        assert_eq!(c.status, 500);
        assert_eq!(c.error, "HTTP 500");
    }

    #[test]
    fn http_get_reports_refused() {
        // bind then drop to get a port nobody listens on
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let c = http_get(&format!("http://{addr}/health"), Duration::from_millis(500));
        assert!(!c.ok);
        assert_eq!(c.status, 0);
        assert!(!c.error.is_empty());
    }

    #[test]
    fn http_only_2xx_is_ok() {
        for (status, want) in [("200 OK", true), ("204 No Content", true), ("404 Not Found", false)] {
            let base = mock_server(status, "");
            let c = http_get(&base, Duration::from_secs(3));
            assert_eq!(c.ok, want, "status {status}");
        }
    }
}

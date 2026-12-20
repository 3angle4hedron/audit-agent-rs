//! Deterministic differential sweep: a pseudo-random stream of `POL1` requests
//! (ASCII only) answered by the in-process Rust twin, the twin binary and the
//! Rattle binary; every answer must be byte-identical.

use audit_agent::policy;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const SEVS: &[&str] = &["blocker", "major", "minor", "info"];
const BAD_SEVS: &[&str] = &["", "MAJOR", "critical", "warn", "blocker ", "blockerx"];
const TEXTS: &[&str] = &[
    "",
    " ",
    "blocker",
    "critical",
    "high",
    "major",
    "minor",
    "low",
    "warning",
    "warn",
    "medium",
    "info",
    "weird",
    "  CRITICAL  ",
    "MAJOR",
    "Minor",
    "Warn",
];
const CODES: &[&str] = &["build", "nonrust", "secrets", "license", "git", "docs", "taste", "stack", "other", ""];
const OK_SUMMARIES: &[&str] = &["all good", "", "LLM taste review: no findings", "no issues found"];
const STATUSES: &[&str] = &["pass", "fail", "skip"];

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() as usize) % n
    }

    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[self.below(xs.len())]
    }
}

fn sev_list(rng: &mut Lcg) -> String {
    let n = rng.below(5);
    let mut parts: Vec<&str> = Vec::new();
    for _ in 0..n {
        parts.push(SEVS[rng.below(SEVS.len())]);
    }
    parts.join(",")
}

fn cats(rng: &mut Lcg) -> String {
    let n = rng.below(4);
    let mut parts: Vec<String> = Vec::new();
    for _ in 0..n {
        parts.push(format!("{}:{}", rng.pick(STATUSES), sev_list(rng)));
    }
    parts.join(";")
}

fn gen(rng: &mut Lcg, i: usize) -> String {
    // Fixed templates every 8th case guarantee every command, flag and outcome.
    let template = if i % 8 == 0 {
        match (i / 8) % 8 {
            0 => format!("POL1\tpenalty\t{}", SEVS[(i / 64) % 4]),
            1 => format!("POL1\tfails\t{}\t{}", SEVS[(i / 64) % 4], (i / 64) % 2),
            2 => format!("POL1\tfrom_llm\t{}", TEXTS[(i / 64) % TEXTS.len()]),
            3 => format!("POL1\tcategory\t{}\t{}\t{}", (i / 64) % 2, OK_SUMMARIES[(i / 64) % 4], sev_list(rng)),
            4 => format!("POL1\tfinalize\t{}", cats(rng)),
            5 => format!("POL1\tcode\t{}", CODES[(i / 64) % CODES.len()]),
            6 => format!("POL1\tpenalty\t{}", BAD_SEVS[(i / 64) % BAD_SEVS.len()]),
            _ => format!("POL1\tcategory\t{}\t{}\t{}", (i / 64) % 2, rng.pick(OK_SUMMARIES), sev_list(rng)),
        }
    } else {
        match rng.below(9) {
            0 => format!("POL1\tpenalty\t{}", rng.pick(SEVS)),
            1 => format!("POL1\tfails\t{}\t{}", rng.pick(SEVS), rng.below(2)),
            2 => format!("POL1\tfrom_llm\t{}", rng.pick(TEXTS)),
            3 => format!("POL1\tcategory\t{}\t{}\t{}", rng.below(2), rng.pick(OK_SUMMARIES), sev_list(rng)),
            4 => format!("POL1\tfinalize\t{}", cats(rng)),
            5 => format!("POL1\tcode\t{}", rng.pick(CODES)),
            6 => format!("POL1\t{}\t{}", rng.pick(SEVS), rng.pick(SEVS)),
            7 => format!("POL1\tpenalty\t{}", rng.pick(BAD_SEVS)),
            _ => format!("POL1\tfinalize\t{}:{}", rng.pick(STATUSES), sev_list(rng)),
        }
    };
    format!("{template}\n")
}

fn rattle_bin() -> Option<String> {
    if let Ok(p) = std::env::var("AUDIT_POLICY_RATTLE_BIN") {
        if !p.is_empty() {
            return Some(p);
        }
    }
    let default = concat!(env!("CARGO_MANIFEST_DIR"), "/rattle/build/audit-policy-rattle");
    if Path::new(default).exists() {
        Some(default.to_string())
    } else {
        None
    }
}

fn run_bin(path: &str, input: &[u8]) -> String {
    let mut child = Command::new(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {path}: {e}"));
    child.stdin.as_mut().expect("stdin").write_all(input).expect("write stdin");
    let out = child.wait_with_output().expect("wait");
    assert_eq!(out.status.code(), Some(0), "{path} exit status");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn randomized_sweep_agrees() {
    let required = std::env::var("AUDIT_POLICY_REQUIRE_RATTLE").is_ok();
    let rattle = rattle_bin();
    if required {
        assert!(rattle.is_some(), "AUDIT_POLICY_REQUIRE_RATTLE set but no Rattle binary found");
    }
    let twin_bin = std::env::var("AUDIT_POLICY_TWIN_BIN").ok().filter(|p| !p.is_empty());
    if rattle.is_none() {
        eprintln!("differential sweep: no Rattle binary; twin in-process only");
    }
    let mut rng = Lcg(0x9e3779b97f4a7c15);
    let cases = 1200usize;
    for i in 0..cases {
        let req = gen(&mut rng, i);
        assert!(req.is_ascii(), "generator emits ASCII only");
        let twin = policy::respond_bytes(req.as_bytes());
        if let Some(p) = &rattle {
            let r = run_bin(p, req.as_bytes());
            assert_eq!(r, twin, "rattle mismatch on {req:?}");
        }
        if let Some(p) = &twin_bin {
            let t = run_bin(p, req.as_bytes());
            assert_eq!(t, twin, "twin binary mismatch on {req:?}");
        }
    }
    eprintln!("differential sweep: {cases} cases; rattle={} twin_bin={}", rattle.is_some(), twin_bin.is_some());
}

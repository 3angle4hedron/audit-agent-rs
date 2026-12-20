//! Pure-Rust twin of the Rattle scoring core in `../core/src/main.rt`.
//!
//! Both speak the `POL1` wire (one tab-separated request line, one response
//! line) and must answer every row of `../vectors/policy-v1.tsv` identically.
//! The main crate uses these functions for the severity, category and repo
//! verdict decisions; the Rattle binary is the parallel core.

pub const MAX_INPUT: usize = 1 << 20;

/// Finding severity, mirroring `model::Severity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sev {
    Blocker,
    Major,
    Minor,
    Info,
}

impl Sev {
    pub fn parse(s: &str) -> Option<Sev> {
        match s {
            "blocker" => Some(Sev::Blocker),
            "major" => Some(Sev::Major),
            "minor" => Some(Sev::Minor),
            "info" => Some(Sev::Info),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Sev::Blocker => "blocker",
            Sev::Major => "major",
            Sev::Minor => "minor",
            Sev::Info => "info",
        }
    }

    /// Points removed from the 100-point repo score.
    pub fn penalty(self) -> i32 {
        match self {
            Sev::Blocker => 20,
            Sev::Major => 8,
            Sev::Minor => 2,
            Sev::Info => 0,
        }
    }

    /// Does this severity fail its category? `major_warn` downgrades majors.
    pub fn fails(self, major_warn: bool) -> bool {
        match self {
            Sev::Blocker => true,
            Sev::Major => !major_warn,
            Sev::Minor | Sev::Info => false,
        }
    }

    /// Map an LLM-provided severity string onto the model. Never Blocker.
    pub fn from_llm(text: &str) -> Sev {
        let low = ascii_trim(text).to_ascii_lowercase();
        match low.as_str() {
            "blocker" | "critical" | "high" | "major" => Sev::Major,
            "minor" | "low" | "warning" | "warn" | "medium" => Sev::Minor,
            _ => Sev::Info,
        }
    }
}

fn is_ascii_ws(c: u8) -> bool {
    matches!(c, 9 | 10 | 11 | 12 | 13 | 32)
}

fn ascii_trim(s: &str) -> String {
    let b = s.as_bytes();
    let mut start = 0usize;
    let mut end = b.len();
    while start < end && is_ascii_ws(b[start]) {
        start += 1;
    }
    while end > start && is_ascii_ws(b[end - 1]) {
        end -= 1;
    }
    b[start..end].iter().map(|c| *c as char).collect()
}

fn split_tabs(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if c == '\t' {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

fn parse_sevs(s: &str) -> Result<Vec<Sev>, &'static str> {
    let mut out: Vec<Sev> = Vec::new();
    if s.is_empty() {
        return Ok(out);
    }
    for part in s.split(',') {
        match Sev::parse(&ascii_trim(part)) {
            Some(v) => out.push(v),
            None => return Err("bad_severity"),
        }
    }
    Ok(out)
}

/// A category's status and summary from its finding severities.
pub struct CatOut {
    pub status: &'static str,
    pub summary: String,
}

pub fn category(major_warn: bool, ok_summary: &str, sevs: &[Sev]) -> CatOut {
    let mut blocker = 0usize;
    let mut major = 0usize;
    let mut minor = 0usize;
    let mut info = 0usize;
    let mut any_fail = false;
    let mut all_info = true;
    for &s in sevs {
        match s {
            Sev::Blocker => blocker += 1,
            Sev::Major => major += 1,
            Sev::Minor => minor += 1,
            Sev::Info => info += 1,
        }
        if s.fails(major_warn) {
            any_fail = true;
        }
        if s != Sev::Info {
            all_info = false;
        }
    }
    let status = if any_fail { "fail" } else { "pass" };
    let summary = if all_info {
        ok_summary.to_string()
    } else {
        format!("{} finding(s): {} blocker, {} major, {} minor, {} info", sevs.len(), blocker, major, minor, info)
    };
    CatOut { status, summary }
}

/// One category as `finalize` sees it: whether it failed, and its severities.
pub struct Cat {
    pub failed: bool,
    pub sevs: Vec<Sev>,
}

/// A repo's score, verdict and counts from its categories.
pub struct RepoOut {
    pub score: u32,
    pub passed: bool,
    pub blocker: usize,
    pub major: usize,
    pub minor: usize,
    pub info: usize,
}

pub fn finalize(cats: &[Cat]) -> RepoOut {
    let mut blocker = 0usize;
    let mut major = 0usize;
    let mut minor = 0usize;
    let mut info = 0usize;
    let mut penalty_sum = 0i32;
    let mut any_failed = false;
    for cat in cats {
        if cat.failed {
            any_failed = true;
        }
        for &s in &cat.sevs {
            match s {
                Sev::Blocker => blocker += 1,
                Sev::Major => major += 1,
                Sev::Minor => minor += 1,
                Sev::Info => info += 1,
            }
            penalty_sum += s.penalty();
        }
    }
    let raw = 100 - penalty_sum;
    let score = if raw < 0 {
        0
    } else if raw > 100 {
        100
    } else {
        raw as u32
    };
    RepoOut { score, passed: !any_failed, blocker, major, minor, info }
}

fn parse_cat(s: &str) -> Result<Cat, &'static str> {
    let b = s.as_bytes();
    let Some(colon) = b.iter().position(|c| *c == b':') else {
        return Err("bad_cat");
    };
    let st: String = b[..colon].iter().map(|c| *c as char).collect();
    let failed = match st.as_str() {
        "pass" => false,
        "fail" => true,
        "skip" => false,
        _ => return Err("bad_status"),
    };
    let rest: String = b[colon + 1..].iter().map(|c| *c as char).collect();
    let sevs = parse_sevs(&rest)?;
    Ok(Cat { failed, sevs })
}

fn parse_cats(s: &str) -> Result<Vec<Cat>, &'static str> {
    let mut out: Vec<Cat> = Vec::new();
    if s.is_empty() {
        return Ok(out);
    }
    for part in s.split(';') {
        out.push(parse_cat(part)?);
    }
    Ok(out)
}

/// Three-letter code for a category, used in the summary table.
pub fn category_code(name: &str) -> &'static str {
    match name {
        "build" => "BLD",
        "nonrust" => "NRS",
        "secrets" => "SEC",
        "license" => "LIC",
        "git" => "GIT",
        "docs" => "DOC",
        "taste" => "TST",
        "stack" => "STK",
        _ => "???",
    }
}

fn parse_flag(s: &str) -> Result<bool, &'static str> {
    match s {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err("bad_flag"),
    }
}

fn handle(line: &str) -> String {
    let fields = split_tabs(line);
    if fields.first().map(|f| f.as_str()) != Some("POL1") {
        return "ERR bad_header\n".to_string();
    }
    let Some(cmd) = fields.get(1).map(|f| f.as_str()) else {
        return "ERR bad_command\n".to_string();
    };
    match cmd {
        "penalty" => {
            if fields.len() != 3 {
                return "ERR bad_arity\n".to_string();
            }
            match Sev::parse(&fields[2]) {
                Some(v) => format!("{}\n", v.penalty()),
                None => "ERR bad_severity\n".to_string(),
            }
        }
        "fails" => {
            if fields.len() != 4 {
                return "ERR bad_arity\n".to_string();
            }
            let Some(sev) = Sev::parse(&fields[2]) else {
                return "ERR bad_severity\n".to_string();
            };
            match parse_flag(&fields[3]) {
                Ok(w) => format!("{}\n", u8::from(sev.fails(w))),
                Err(e) => format!("ERR {e}\n"),
            }
        }
        "from_llm" => {
            if fields.len() != 3 {
                return "ERR bad_arity\n".to_string();
            }
            format!("{}\n", Sev::from_llm(&fields[2]).as_str())
        }
        "category" => {
            if fields.len() != 5 {
                return "ERR bad_arity\n".to_string();
            }
            let w = match parse_flag(&fields[2]) {
                Ok(v) => v,
                Err(e) => return format!("ERR {e}\n"),
            };
            let sevs = match parse_sevs(&fields[4]) {
                Ok(v) => v,
                Err(e) => return format!("ERR {e}\n"),
            };
            let out = category(w, &fields[3], &sevs);
            format!("{}\t{}\n", out.status, out.summary)
        }
        "finalize" => {
            if fields.len() != 3 {
                return "ERR bad_arity\n".to_string();
            }
            let cats = match parse_cats(&fields[2]) {
                Ok(v) => v,
                Err(e) => return format!("ERR {e}\n"),
            };
            let out = finalize(&cats);
            format!(
                "{}\t{}\t{}\t{}\t{}\t{}\n",
                out.score,
                u8::from(out.passed),
                out.blocker,
                out.major,
                out.minor,
                out.info
            )
        }
        "code" => {
            if fields.len() != 3 {
                return "ERR bad_arity\n".to_string();
            }
            format!("{}\n", category_code(&fields[2]))
        }
        _ => "ERR bad_command\n".to_string(),
    }
}

/// Answer a whole stdin buffer as the Rattle core does, including framing errors.
pub fn respond_bytes(buf: &[u8]) -> String {
    if buf.len() > MAX_INPUT {
        return "ERR too_large\n".to_string();
    }
    if buf.iter().any(|b| *b >= 128) {
        return "ERR non_ascii\n".to_string();
    }
    let s: String = buf.iter().map(|b| *b as char).collect();
    let Some(body) = s.strip_suffix('\n') else {
        return "ERR bad_line\n".to_string();
    };
    if body.bytes().any(|c| c == 10) {
        return "ERR trailing_data\n".to_string();
    }
    handle(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn penalties_and_failures() {
        assert_eq!(Sev::Blocker.penalty(), 20);
        assert_eq!(Sev::Major.penalty(), 8);
        assert_eq!(Sev::Minor.penalty(), 2);
        assert_eq!(Sev::Info.penalty(), 0);
        assert!(Sev::Blocker.fails(true));
        assert!(Sev::Major.fails(false));
        assert!(!Sev::Major.fails(true));
        assert!(!Sev::Minor.fails(false));
        assert!(!Sev::Info.fails(false));
    }

    #[test]
    fn llm_severity_never_blocker() {
        assert_eq!(Sev::from_llm("BLOCKER"), Sev::Major);
        assert_eq!(Sev::from_llm("  critical "), Sev::Major);
        assert_eq!(Sev::from_llm("medium"), Sev::Minor);
        assert_eq!(Sev::from_llm("warn"), Sev::Minor);
        assert_eq!(Sev::from_llm("weird"), Sev::Info);
    }

    #[test]
    fn category_status_and_summary() {
        let ok = category(false, "all good", &[]);
        assert_eq!(ok.status, "pass");
        assert_eq!(ok.summary, "all good");
        let infos = category(false, "all good", &[Sev::Info]);
        assert_eq!(infos.summary, "all good");
        let m = category(true, "all good", &[Sev::Major]);
        assert_eq!(m.status, "pass");
        assert_eq!(m.summary, "1 finding(s): 0 blocker, 1 major, 0 minor, 0 info");
        let m2 = category(false, "all good", &[Sev::Major]);
        assert_eq!(m2.status, "fail");
    }

    #[test]
    fn score_clamps_at_zero_and_passed_ignores_majors() {
        let cats = vec![Cat {
            failed: false,
            sevs: vec![Sev::Blocker, Sev::Blocker, Sev::Blocker, Sev::Blocker, Sev::Blocker, Sev::Major],
        }];
        let out = finalize(&cats);
        assert_eq!(out.score, 0);
        assert!(out.passed);
        assert_eq!((out.blocker, out.major, out.minor, out.info), (5, 1, 0, 0));
        let cats2 = vec![Cat { failed: true, sevs: vec![Sev::Minor] }];
        let out2 = finalize(&cats2);
        assert_eq!(out2.score, 98);
        assert!(!out2.passed);
    }
}

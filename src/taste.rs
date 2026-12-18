//! Optional `taste` category: a free-LLM design review of README tone/clarity and
//! code smells. Keyless OVHcloud endpoint first, `free-council council` fallback.
//! Never blocks: if no seat answers the category is SKIP with an honest note.

use crate::model::*;
use crate::util::*;
use regex::Regex;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const OVH_URL: &str = "https://oai.endpoints.kepler.ai.cloud.ovh.net/v1/chat/completions";
const OVH_MODELS: &[&str] = &["DeepSeek-V4.1-Flash-1017", "Qwen3.5-397B-A17B"];

pub struct PromptInput {
    pub name: String,
    pub readme: String,
    pub smells: String,
}

pub struct LlmItem {
    pub severity: String,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub message: String,
    pub fix: String,
}

pub fn receipt_dir() -> PathBuf {
    if let Ok(d) = std::env::var("AUDIT_AGENT_RECEIPTS") {
        if !d.trim().is_empty() {
            return PathBuf::from(d);
        }
    }
    home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".local/share/audit-agent/receipts")
}

/// Quick deterministic code-smell summary fed to the LLM alongside the README.
pub fn smell_summary(root: &Path) -> String {
    let src = root.join("src");
    let mut files = 0usize;
    let mut loc = 0usize;
    let mut unwrap = 0usize;
    let mut expect = 0usize;
    let mut todo = 0usize;
    let mut panic = 0usize;
    let mut unsafe_n = 0usize;
    let re_unwrap = Regex::new(r"\.unwrap\(\)").expect("unwrap regex");
    let re_expect = Regex::new(r"\.expect\(").expect("expect regex");
    let re_todo = Regex::new(r"\b(todo!|unimplemented!)\s*\(").expect("todo regex");
    let re_panic = Regex::new(r"\bpanic!\s*\(").expect("panic regex");
    let re_unsafe = Regex::new(r"\bunsafe\s*(\{|fn\b|impl\b|trait\b)").expect("unsafe regex");
    if src.is_dir() {
        for f in walk(&src, SKIP_DIRS) {
            if f.extension().map(|e| e != "rs").unwrap_or(true) {
                continue;
            }
            let Some(text) = read_text(&f) else { continue };
            files += 1;
            loc += text.lines().count();
            unwrap += re_unwrap.find_iter(&text).count();
            expect += re_expect.find_iter(&text).count();
            todo += re_todo.find_iter(&text).count();
            panic += re_panic.find_iter(&text).count();
            unsafe_n += re_unsafe.find_iter(&text).count();
        }
    }
    format!(
        "src files: {files}, lines: {loc}; unwrap(): {unwrap}, expect(: {expect}, stubbed todo/unimplemented macros: {todo}, panic!(): {panic}, unsafe items: {unsafe_n}; \
         top-level entries: {}",
        fs::read_dir(root)
            .map(|rd| {
                let mut names: Vec<String> = rd
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .collect();
                names.sort();
                names.join(", ")
            })
            .unwrap_or_default()
    )
}

pub fn input_for(root: &Path, name: &str) -> PromptInput {
    let readme = read_text(&root.join("README.md")).unwrap_or_default();
    PromptInput { name: name.to_string(), readme: truncate_chars(&readme, 3500), smells: smell_summary(root) }
}

pub fn build_prompt(inputs: &[PromptInput]) -> String {
    let mut s = String::new();
    s.push_str(
        "You are a blunt senior Rust reviewer doing a docs and code-smell pass. Read the README excerpt and the code-smell summary for each project.\n\
         Judge: README tone and clarity (is the first screen concrete? does it say what the tool does, how to run it, what it needs?), claims that sound unproven, missing sections, and code smells the summary suggests.\n\
         Answer with ONE JSON object and nothing else (no markdown fence):\n\
         {\"verdict\":\"one line\",\"findings\":[{\"severity\":\"major|minor|info\",\"file\":\"path or null\",\"line\":null,\"message\":\"one sentence\",\"fix\":\"one-line fix\"}]}\n\
         Rules: at most 8 findings; only cite paths you were given; no invented facts; major only for something a new user would actually hit.\n\n",
    );
    for i in inputs {
        s.push_str(&format!(
            "## Project {}\nREADME excerpt:\n{}\nCode-smell summary:\n{}\n\n",
            i.name, i.readme, i.smells
        ));
    }
    s
}

struct Answer {
    answered: bool,
    source: String,
    text: String,
    note: String,
}

fn sanitize_name(name: &str) -> String {
    let out: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .take(40)
        .collect();
    if out.is_empty() {
        "taste".to_string()
    } else {
        out
    }
}

fn ovh_ask(model: &str, prompt: &str, timeout_secs: u64) -> Result<String, String> {
    let body = serde_json::json!({
        "model": model,
        "messages": [{"role": "user", "content": prompt}],
        "temperature": 0.2,
        "max_tokens": 900
    });
    let resp = ureq::post(OVH_URL)
        .timeout(Duration::from_secs(timeout_secs))
        .set("Content-Type", "application/json")
        .send_string(&body.to_string())
        .map_err(|e| e.to_string())?;
    let txt = resp.into_string().map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&txt).map_err(|e| format!("bad json: {e}"))?;
    let content = v["choices"][0]["message"]["content"].as_str().unwrap_or("").trim().to_string();
    if content.is_empty() {
        Err("empty content".to_string())
    } else {
        Ok(content)
    }
}

fn ask_llm(prompt: &str, timeout_secs: u64, receipt_name: &str) -> Answer {
    let mut answer = Answer { answered: false, source: String::new(), text: String::new(), note: String::new() };
    let mut notes: Vec<String> = Vec::new();
    for model in OVH_MODELS {
        match ovh_ask(model, prompt, timeout_secs) {
            Ok(text) => {
                answer.answered = true;
                answer.source = format!("ovhcloud:{model}");
                answer.text = text;
                break;
            }
            Err(e) => notes.push(format!("{model}: {e}")),
        }
    }
    if !answer.answered {
        if let Some(p) = which("free-council") {
            let prog = p.to_string_lossy().to_string();
            let seat_timeout = timeout_secs.to_string();
            match run_timeout(
                &prog,
                &["council", prompt, "--max-seats", "2", "--timeout", &seat_timeout],
                None,
                &[],
                Duration::from_secs(timeout_secs + 45),
            ) {
                Ok(o) if o.ok() && !o.stdout.trim().is_empty() => {
                    answer.answered = true;
                    answer.source = "free-council".to_string();
                    answer.text = o.stdout;
                }
                Ok(o) => notes.push(format!("free-council: exit {}", o.code.unwrap_or(-1))),
                Err(e) => notes.push(format!("free-council: {e}")),
            }
        } else {
            notes.push("free-council not on PATH".to_string());
        }
    }
    if !answer.answered {
        answer.note = format!("no free LLM seat answered ({}); taste review skipped", notes.join("; "));
    }
    // Receipt is written in every case so an unattended run can show what was asked.
    let dir = receipt_dir();
    let _ = fs::create_dir_all(&dir);
    let receipt = serde_json::json!({
        "tool": "audit-agent",
        "ts_unix": unix_now(),
        "scope": receipt_name,
        "source": answer.source,
        "answered": answer.answered,
        "note": answer.note,
        "prompt": prompt,
        "response": answer.text,
    });
    let path = dir.join(format!("{}-{}.json", unix_now(), sanitize_name(receipt_name)));
    if fs::write(&path, serde_json::to_string_pretty(&receipt).unwrap_or_default()).is_ok() && answer.answered {
        answer.note = format!("receipt: {}", path.display());
    }
    answer
}

/// Parse the first JSON object in the model reply into findings.
pub fn parse_llm_json(text: &str) -> Option<Vec<LlmItem>> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end <= start {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&text[start..=end]).ok()?;
    let arr = v.get("findings")?.as_array()?;
    let mut out = Vec::new();
    for it in arr {
        let message = it.get("message").and_then(|m| m.as_str()).unwrap_or("").trim().to_string();
        if message.is_empty() {
            continue;
        }
        let fix = it.get("fix").and_then(|m| m.as_str()).unwrap_or("see the message").to_string();
        let severity = it.get("severity").and_then(|s| s.as_str()).unwrap_or("minor").to_string();
        let file =
            it.get("file").and_then(|s| s.as_str()).filter(|s| !s.is_empty() && *s != "null").map(|s| s.to_string());
        let line = it.get("line").and_then(|n| n.as_u64()).map(|n| n as u32);
        out.push(LlmItem { severity, file, line, message, fix });
    }
    Some(out)
}

fn skipped_taste(reason: &str) -> CategoryReport {
    let mut f = Finding::new(
        "TASTE.SKIPPED",
        Severity::Info,
        format!("LLM taste review skipped: {reason}"),
        "run again later, or add a free seat for `free-council council`",
    );
    f.category = Some("taste".to_string());
    CategoryReport { name: "taste".to_string(), status: Status::Skip, summary: reason.to_string(), findings: vec![f] }
}

/// Build the `taste` category card from the optional LLM review.
pub fn category_for(inputs: Vec<PromptInput>, cfg: &Config, receipt_name: &str) -> CategoryReport {
    if inputs.iter().all(|i| i.readme.trim().is_empty()) {
        return skipped_taste("no README content to review");
    }
    if std::env::var("AUDIT_LLM_OFF").is_ok() {
        return skipped_taste("LLM taste review disabled (AUDIT_LLM_OFF)");
    }
    let prompt = build_prompt(&inputs);
    let ans = ask_llm(&prompt, 60, receipt_name);
    if !ans.answered {
        return skipped_taste(&ans.note);
    }
    let mut findings: Vec<Finding> = Vec::new();
    match parse_llm_json(&ans.text) {
        Some(items) => {
            for it in items.into_iter().take(8) {
                findings.push(
                    Finding::new("TASTE.LLM", Severity::from_llm(&it.severity), it.message, it.fix)
                        .at_opt(it.file, it.line),
                );
            }
        }
        None => findings.push(Finding::new(
            "TASTE.RAW",
            Severity::Info,
            format!("LLM answered ({}) but not as JSON: {}", ans.source, truncate_chars(ans.text.trim(), 200)),
            format!("see the receipt ({})", ans.note),
        )),
    }
    let mut cat = CategoryReport::from_findings("taste", findings, cfg.major_warn, "LLM taste review: no findings");
    cat.summary = format!("{} [{}]", cat.summary, ans.source);
    cat
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_json_inside_prose_or_fence() {
        let reply = "Here is my review:\n```json\n{\"verdict\":\"ok\",\"findings\":[{\"severity\":\"major\",\"file\":\"README.md\",\"line\":3,\"message\":\"The first screen does not say what the tool does\",\"fix\":\"lead with one concrete sentence\"},{\"severity\":\"minor\",\"message\":\"x\"}]}\n```";
        let items = parse_llm_json(reply).expect("json");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].file.as_deref(), Some("README.md"));
        assert_eq!(items[0].line, Some(3));
        assert_eq!(Severity::from_llm(&items[0].severity), Severity::Major);
        assert_eq!(Severity::from_llm("blocker"), Severity::Major);
        assert_eq!(Severity::from_llm("info"), Severity::Info);
        assert_eq!(Severity::from_llm("weird"), Severity::Info);
    }

    #[test]
    fn non_json_reply_returns_none() {
        assert!(parse_llm_json("no json here").is_none());
        assert!(parse_llm_json("{\"verdict\":\"ok\"}").is_none());
    }

    #[test]
    fn prompt_carries_readme_and_smell_summary() {
        let p = build_prompt(&[PromptInput {
            name: "demo".to_string(),
            readme: "DEMO README BODY".to_string(),
            smells: "unwrap(): 3".to_string(),
        }]);
        assert!(p.contains("DEMO README BODY"));
        assert!(p.contains("unwrap(): 3"));
        assert!(p.contains("findings"));
    }

    #[test]
    fn llm_off_skips_without_network() {
        let d = std::env::temp_dir().join(format!("audit-agent-taste-{}", std::process::id()));
        let _ = fs::create_dir_all(&d);
        fs::write(d.join("README.md"), "# demo\n").unwrap();
        std::env::set_var("AUDIT_LLM_OFF", "1");
        let cat = category_for(vec![input_for(&d, "demo")], &Config::new(), "demo");
        std::env::remove_var("AUDIT_LLM_OFF");
        assert_eq!(cat.status, Status::Skip);
        assert!(cat.findings.iter().any(|f| f.code == "TASTE.SKIPPED"));
        let _ = fs::remove_dir_all(&d);
    }
}

//! Process, filesystem and text helpers shared by the checks.

use regex::Regex;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static TMP_ID: AtomicUsize = AtomicUsize::new(0);

/// Directories never walked or counted as source.
pub const SKIP_DIRS: &[&str] =
    &[".git", "target", "node_modules", "build", "attic", "backups", "vendor", ".venv", "venv", "__pycache__"];

/// Captured output of a finished or timed-out child process.
#[derive(Debug, Clone)]
pub struct CmdOut {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub duration_ms: u64,
}

impl CmdOut {
    pub fn ok(&self) -> bool {
        self.code == Some(0) && !self.timed_out
    }

    pub fn combined(&self) -> String {
        if self.stderr.trim().is_empty() {
            self.stdout.clone()
        } else if self.stdout.trim().is_empty() {
            self.stderr.clone()
        } else {
            format!("{}\n{}", self.stdout, self.stderr)
        }
    }

    /// First `n` non-empty lines, trimmed, capped at 700 characters.
    pub fn brief(&self, n: usize) -> String {
        let mut lines: Vec<String> = self
            .combined()
            .lines()
            .map(|l| l.trim_end().to_string())
            .filter(|l| !l.trim().is_empty())
            .take(n)
            .collect();
        if lines.is_empty() {
            return String::new();
        }
        let mut s = lines.join("\n");
        if s.chars().count() > 700 {
            s = s.chars().take(700).collect::<String>() + " ...";
        }
        lines.clear();
        s
    }
}

/// Run a program with a hard timeout. Output goes to temp files so a chatty child
/// cannot deadlock on a full pipe; the files are removed before returning.
pub fn run_timeout(
    program: &str,
    args: &[&str],
    cwd: Option<&Path>,
    envs: &[(&str, &str)],
    timeout: Duration,
) -> std::io::Result<CmdOut> {
    let id = TMP_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir();
    let pid = std::process::id();
    let out_path = dir.join(format!("audit-agent-{pid}-{id}.out"));
    let err_path = dir.join(format!("audit-agent-{pid}-{id}.err"));
    let out_file = fs::File::create(&out_path)?;
    let err_file = fs::File::create(&err_path)?;
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::from(out_file)).stderr(Stdio::from(err_file));
    if let Some(c) = cwd {
        cmd.current_dir(c);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let start = Instant::now();
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = fs::remove_file(&out_path);
            let _ = fs::remove_file(&err_path);
            return Err(e);
        }
    };
    let mut timed_out = false;
    let mut code: Option<i32> = None;
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                code = st.code();
                break;
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_file(&out_path);
                let _ = fs::remove_file(&err_path);
                return Err(e);
            }
        }
    }
    let stdout = read_lossy(&out_path);
    let stderr = read_lossy(&err_path);
    let _ = fs::remove_file(&out_path);
    let _ = fs::remove_file(&err_path);
    Ok(CmdOut {
        code,
        stdout: strip_ansi(&stdout),
        stderr: strip_ansi(&stderr),
        timed_out,
        duration_ms: start.elapsed().as_millis() as u64,
    })
}

fn read_lossy(path: &Path) -> String {
    match fs::read(path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::new(),
    }
}

pub fn strip_ansi(s: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\x1b\[[0-9;?]*[a-zA-Z]").expect("ansi regex"));
    re.replace_all(s, "").into_owned()
}

/// Run a git command in `root`. Returns None when git cannot be spawned.
pub fn git(args: &[&str], root: &Path, timeout: Duration) -> Option<CmdOut> {
    run_timeout("git", args, Some(root), &[], timeout).ok()
}

pub fn is_git(root: &Path) -> bool {
    git(&["rev-parse", "--is-inside-work-tree"], root, Duration::from_secs(10))
        .map(|o| o.ok() && o.stdout.trim() == "true")
        .unwrap_or(false)
}

pub fn is_executable(p: &Path) -> bool {
    match fs::metadata(p) {
        Ok(m) => {
            if !m.is_file() {
                return false;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                m.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            {
                true
            }
        }
        Err(_) => false,
    }
}

/// Locate an executable on PATH.
pub fn which(name: &str) -> Option<PathBuf> {
    if name.contains('/') || name.contains('\\') {
        let p = PathBuf::from(name);
        return if is_executable(&p) { Some(p) } else { None };
    }
    let path = std::env::var_os("PATH")?;
    let exts: Vec<String> = path_extensions();
    for dir in std::env::split_paths(&path) {
        let p = dir.join(name);
        if is_executable(&p) {
            return Some(p);
        }
        for ext in &exts {
            let p = dir.join(format!("{name}{ext}"));
            if is_executable(&p) {
                return Some(p);
            }
        }
    }
    None
}

/// Windows resolves executables through PATHEXT (`.EXE`, `.CMD`, ...); elsewhere the
/// bare name is the only candidate.
fn path_extensions() -> Vec<String> {
    #[cfg(windows)]
    {
        let raw = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
        raw.split(';')
            .map(|e| e.trim().to_ascii_lowercase())
            .filter(|e| !e.is_empty())
            .collect()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Files under `root`, skipping `skip` directory names, sorted, never following symlinks.
pub fn walk(root: &Path, skip: &[&str]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    walk_inner(root, skip, &mut out, 0);
    out.sort();
    out
}

fn walk_inner(dir: &Path, skip: &[&str], out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 14 {
        return;
    }
    let rd = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    for entry in rd.flatten() {
        let ft = match entry.file_type() {
            Ok(f) => f,
            Err(_) => continue,
        };
        let path = entry.path();
        if ft.is_dir() {
            let name = entry.file_name();
            let ns = name.to_string_lossy();
            if skip.contains(&ns.as_ref()) {
                continue;
            }
            walk_inner(&path, skip, out, depth + 1);
        } else if ft.is_file() {
            out.push(path);
        }
    }
}

/// UTF-8 text of a regular file (None for binaries, huge files, or read errors).
pub fn read_text(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 4_000_000 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    if bytes.contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Path relative to `root`, forward slashes.
pub fn rel(path: &Path, root: &Path) -> String {
    let r = match path.strip_prefix(root) {
        Ok(r) => r,
        Err(_) => path,
    };
    let s = r.to_string_lossy().replace('\\', "/");
    if s.is_empty() {
        ".".to_string()
    } else {
        s
    }
}

/// 1-based line number of a byte offset.
pub fn line_of(text: &str, byte: usize) -> u32 {
    let end = byte.min(text.len());
    (text.as_bytes()[..end].iter().filter(|b| **b == b'\n').count() + 1) as u32
}

/// Replace fenced code blocks with blank lines, keeping the line count so line
/// numbers from the cleaned text still point at the original file.
pub fn strip_code_fences(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut fence: Option<&'static str> = None;
    for line in md.lines() {
        let t = line.trim_start();
        let marker = if t.starts_with("```") {
            Some("```")
        } else if t.starts_with("~~~") {
            Some("~~~")
        } else {
            None
        };
        match marker {
            Some(m) => {
                if fence == Some(m) {
                    fence = None;
                } else if fence.is_none() {
                    fence = Some(m);
                }
                out.push('\n');
            }
            None => {
                if fence.is_some() {
                    out.push('\n');
                } else {
                    out.push_str(line);
                    out.push('\n');
                }
            }
        }
    }
    out
}

/// Markdown with fenced blocks blanked and inline code spans dropped, for scanning prose
/// only. Line count is preserved (code spans never span lines).
pub fn strip_markdown_code(md: &str) -> String {
    static INLINE: OnceLock<Regex> = OnceLock::new();
    let re = INLINE.get_or_init(|| Regex::new(r"`[^`\n]*`").expect("inline code regex"));
    re.replace_all(&strip_code_fences(md), "").into_owned()
}

/// Truncate on a character boundary and mark the cut.
pub fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{} ...", s.chars().take(max).collect::<String>())
    }
}

/// First meaningful line of a command output, capped.
pub fn first_line(out: &str) -> String {
    let line = out.lines().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or("(no output)");
    truncate_chars(line, 180)
}

pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Short commit hash for messages.
pub fn short_hash(s: &str) -> String {
    let t = s.trim();
    if t.chars().count() > 10 {
        t.chars().take(10).collect()
    } else {
        t.to_string()
    }
}

/// Expand a leading `~/` using HOME (or USERPROFILE on Windows).
pub fn expand_tilde(p: &str) -> PathBuf {
    let t = p.trim();
    if t == "~" {
        if let Some(h) = home_dir() {
            return h;
        }
    }
    if let Some(rest) = t.strip_prefix("~/") {
        if let Some(h) = home_dir() {
            return h.join(rest);
        }
    }
    PathBuf::from(t)
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_of_counts_newlines() {
        let t = "a\nb\nc";
        assert_eq!(line_of(t, 0), 1);
        assert_eq!(line_of(t, 2), 2);
        assert_eq!(line_of(t, 4), 3);
        assert_eq!(line_of(t, 999), 3);
    }

    #[test]
    fn fences_are_blanked_but_lines_kept() {
        let md = "a\n```sh\nrm -rf [x](missing.md)\n```\nb";
        let clean = strip_code_fences(md);
        assert_eq!(clean.lines().count(), md.lines().count());
        assert!(!clean.contains("missing.md"));
        assert!(clean.contains('a'));
        assert!(clean.contains('b'));
    }

    #[test]
    fn ansi_is_stripped() {
        let s = "\u{1b}[31merror\u{1b}[0m: bad";
        assert_eq!(strip_ansi(s), "error: bad");
    }

    #[cfg(unix)]
    #[test]
    fn run_timeout_captures_and_times_out() {
        let out = run_timeout("sh", &["-c", "echo hi"], None, &[], Duration::from_secs(5)).unwrap();
        assert!(out.ok());
        assert_eq!(out.stdout.trim(), "hi");
        let slow = run_timeout("sleep", &["5"], None, &[], Duration::from_millis(150)).unwrap();
        assert!(slow.timed_out);
        assert!(!slow.ok());
    }
}

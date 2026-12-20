# Architecture

Single Rust crate: a library (`audit_agent`) plus one binary (`audit-agent`). No async
runtime, no background daemon. Each command builds a list of `RepoReport`s, renders them
(human, markdown or JSON) and exits non-zero when any report failed.

```text
main.rs (clap) ──► engine.rs ──► checks/{build,nonrust,secrets,license,git,docs}.rs ──► RepoReport
      │                 │
      │                 ├──► taste.rs   (optional, network, --llm)
      └──► stack.rs ────┴──► RepoReport (kind = "stack")
                         report.rs   human / markdown / JSON
```

## Modules

| File | Role |
|---|---|
| `src/model.rs` | `Severity`, `Status`, `Finding`, `CategoryReport`, `RepoReport`, `Counts`, `Config`; scoring lives in `RepoReport::finalize` |
| `src/util.rs` | `run_timeout` (process + hard timeout + temp-file capture), `walk`, `read_text`, `rel`, `line_of`, `strip_code_fences`, `strip_markdown_code`, `which`, `expand_tilde` |
| `src/checks/build.rs` | cargo roots discovery, the five gates, cargo output parsers, static Rust scan |
| `src/checks/nonrust.rs` | script inventory, glue allowlist, Lobotomy Labs UI shim exception |
| `src/checks/secrets.rs` | tracked-file scan, key/bearer/path/handle/persona rules |
| `src/checks/license.rs` | LICENSE text, README stack/credits, relative markdown link resolution |
| `src/checks/git.rs` | worktree, push state, `.gitignore`, tracked secret paths, `gh run list` |
| `src/checks/docs.rs` | README structure, badges, hero, sections, slop/placeholder/long-line/duplicate/naming |
| `src/stack.rs` | binaries, subcommands, HTTP health, free-council token gate, systemd units; `http_get` |
| `src/taste.rs` | prompt builder, smell summary, OVHcloud keyless call, free-council fallback, receipt, JSON parse |
| `src/report.rs` | `human_report`, `summary_table`, `markdown_report`, `json_report` |
| `src/engine.rs` | default paths, `scan_repo`, `scan_paths` (thread pool by chunks of `--jobs`) |
| `src/main.rs` | CLI definitions, `--category` validation, exit codes, `--report` writing |

## Flow

1. `main` parses the command into a `Config` (`fast`, `fix_safe`, `major_warn`, `llm`,
   `timeout_secs`, `jobs`, `categories`) plus paths.
2. `engine::scan_paths` chunks paths into groups of `jobs`, runs `scan_repo` for each in
   `std::thread::scope`, and keeps input order. A thread panic becomes a failed report
   (`AUDIT.PANIC`), never a crash.
3. `scan_repo` canonicalizes the path, runs the requested categories in a fixed order
   (`build`, `nonrust`, `secrets`, `license`, `git`, `docs`, optional `taste`), and calls
   `finalize` to compute counts, score and pass flag.
4. Each check returns `CategoryReport`. `CategoryReport::from_findings` tags findings with
   the category, sorts by severity then location, and sets FAIL when any finding fails
   under `major_warn`.
5. `main::finish` prints JSON or the human report, writes the markdown file when asked
   (message on stderr so stdout stays clean for `--json`), and returns exit 1 if any
   report failed.

## Design decisions

- **Deterministic first, LLM optional.** Every failing check is reproducible from files
  and command output. The LLM review is its own category, `SKIP` when no seat answers,
  and its severities are capped at major.
- **One finding shape.** Code, severity, optional `file:line`, message, one-line fix,
  optional detail. Renders the same in terminal, markdown and JSON.
- **Process output through temp files.** `run_timeout` redirects stdout/stderr to temp
  files and polls `try_wait`, killing the child at the deadline. A noisy `cargo test`
  cannot block on a full pipe, and timeouts are always bounded.
- **No shell for logic.** Processes are spawned directly with argument arrays. Only the
  demo and install glue are POSIX shell. `tests/cli.rs` spawns real binaries and mock
  HTTP servers (std `TcpListener`), no extra test crates.
- **Public-safe defaults.** No hardcoded repo list in the binary: default paths come from
  `$AUDIT_AGENT_PATHS`, then `~/.config/audit-agent/repos.txt`, then `.`. Sensitive
  literals the scanner bans are assembled from parts in its own source so the repo never
  contains them.
- **Markdown parsing is conservative.** Fenced blocks are blanked (line count kept),
  inline code spans dropped, then links matched by three regexes. Targets with a scheme,
  anchor, `$`, `{` or empty path are ignored. `/`-rooted targets resolve against the repo
  root, others against the markdown file's directory.
- **Parallelism is bounded by chunks.** Cargo gates are CPU heavy; `--jobs 4` default keeps
  memory reasonable while still cutting a multi-repo scan to the slowest few repos.

## Scoring

`RepoReport::finalize` sums `Severity::penalty()` over every finding in every category:
blocker 20, major 8, minor 2, info 0. `score = clamp(100 - penalty, 0, 100)`. `passed` is
true when no category has `Status::Fail`. `CategoryReport` FAILs when a blocker exists, or
a major exists and `--major-warn` is off.

## Adding a check

1. Pick the category module and a new stable code (`CATEGORY.NAME`).
2. Push a `Finding::new(code, severity, message, fix)` with `.at(file, line)` when a
   location exists and `.with_detail(text)` for the first lines of tool output.
3. Cap repetitive hits (see `CAP` in `build.rs`, 25 in `license.rs`, 300 in `secrets.rs`)
   and add one summary finding for the overflow.
4. Add a unit test for any pure parser (cargo output, `gh` JSON, markdown links, LLM
   reply), and extend `tests/cli.rs` fixtures for end-to-end behaviour.
5. Document the code in `docs/MANUAL.md` (table row: severity, trigger, fix).
6. Run the gates in `CONTRIBUTING.md`.

## Report JSON

`report::json_report` emits `tool`, `version`, `generated_unix`, `summary`
(`targets`, `passed`, `failed`), and `reports` (the serialized `RepoReport`s). The field
set is a public contract; add fields, do not rename existing ones.

## Non-goals

- No autofix beyond `cargo fmt --all` under `--fix-safe`.
- No network access unless `stack` (local HTTP only) or `--llm` (public LLM endpoints).
- No editing or deleting repo files; the audit is read-only.

<div align="center">

<pre>
 ▄▀█ █░█ █▀▄ █ ▀█▀   ▄▀█ █▀▀ █▀▀ █▄░█ ▀█▀
 █▀█ █▄█ █▄█ █ ░█░   █▀█ █▄█ ██▄ █░▀█ ░█░
</pre>

**Cargo gates prove it builds. audit-agent checks everything else.**

[![Rust](https://img.shields.io/badge/rust-1.80%2B-orange?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![CI](https://img.shields.io/github/actions/workflow/status/hunterlaidlawwork/audit-agent-rs/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/hunterlaidlawwork/audit-agent-rs/actions/workflows/ci.yml)
[![Audit](https://img.shields.io/github/actions/workflow/status/hunterlaidlawwork/audit-agent-rs/audit.yml?branch=main&style=flat-square&label=Audit)](https://github.com/hunterlaidlawwork/audit-agent-rs/actions/workflows/audit.yml)
[![license](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](LICENSE)
[![platform](https://img.shields.io/badge/platform-Linux%20%7C%20macOS-9aa7b4?style=flat-square)](https://www.rust-lang.org)
[![version](https://img.shields.io/badge/version-0.1.0-informational?style=flat-square)](https://github.com/hunterlaidlawwork/audit-agent-rs/releases/latest)

<img src="docs/img/hero.png" alt="audit-agent scanning a clean and a defective fixture repo: per-category PASS/FAIL cards, findings with file:line and one-line fixes, and a summary table" width="760">

</div>

---

## What this part is

**What:** Rust audit CLI that scans one or many repos in parallel and prints a score card: build, docs, license, Rust-only logic, secrets, git and CI hygiene, and stack contracts including hub health and systemd units.
**Why:** Catches the things cargo test does not prove before a repo or the stack ships.
**Interfaces:** CLI `audit-agent scan PATH... [--report FILE]`, `audit-agent repo PATH`, `audit-agent stack [--json]`, `audit-agent taste PATH [--llm]`; plugins agent skill audit-agent
**Health:** `audit-agent --version && audit-agent stack`
**Depends on:** none · **Used by:** hermes-powerkit, CI · self-description: `stack-part.json`

## About

A repo can pass `cargo test` and still be unfit to publish. The README is missing a
license. A helper script is written in Python. A key is sitting in `src/`. Local HEAD was
never pushed. CI for the current commit failed. The docs read like a brochure. And the
hubs this repo is supposed to talk to are down.

`audit-agent` runs those checks in one pass, per repo, in parallel, and prints a report
card: a score out of 100, PASS/FAIL for each category, and every finding with
`file:line`, a severity, and a one-line fix. Exit code is non-zero when any category
fails, so it drops straight into CI or a pre-push hook.

```sh
audit-agent scan ../repo-a ../repo-b ../repo-c --report report.md
```

```
== repo-a   FAIL   64/100
   build    PASS  cargo fmt, clippy, test, rustdoc and release build all pass
   nonrust  PASS  2 non-Rust file(s) checked; only allowed glue and thin UI shims
   secrets  FAIL  1 finding(s): 1 blocker, 0 major, 0 minor, 0 info
   license  PASS  MIT LICENSE; README stack/credits present; relative links resolve
   git      FAIL  2 finding(s): 0 blocker, 1 major, 0 minor, 1 info
   docs     PASS  README badges, hero image, required sections; docs present
   findings:
     BLOCKER SEC.PATH           src/config.rs:41   personal home path under /home/<user>/...
             fix: use ~ or $HOME in docs and scripts, or a placeholder path
```

## Quick start

```sh
# one repo, human output
audit-agent repo ~/src/myproject

# several repos, parallel, markdown report, JSON on stdout
audit-agent scan ~/src/a ~/src/b ~/src/c --jobs 4 --report ~/.local/share/audit-agent/report.md

# skip the cargo gates while a repo is being edited
audit-agent scan ~/src/a --fast

# installed stack: binaries, subcommands, hub health, systemd user units
audit-agent stack

# docs and tone heuristics, then the optional free-LLM taste review
audit-agent taste ~/src/a --llm
```

## Install

```sh
sh install.sh                 # builds with cargo, installs ~/.local/bin/audit-agent
# or
cargo install --path . --locked
# or a prebuilt Linux x86_64 binary from the GitHub release
curl -fsSL https://github.com/hunterlaidlawwork/audit-agent-rs/releases/latest/download/audit-agent-v0.1.0-x86_64-linux -o audit-agent && chmod +x audit-agent
```

Once installed, `audit-agent` is picked up by the `stack` command along with the other
Hermes stack binaries.

## Commands

| Command | What it does |
|---|---|
| `audit-agent scan [PATH...] [--json] [--report FILE.md]` | Full scan of each path: all repo categories, optional stack row |
| `audit-agent repo <PATH>` | Full scan of one repo; same `--json`, `--report`, `--category`, `--fast`, `--fix-safe`, `--llm`, `--major-warn`, `--timeout` flags |
| `audit-agent stack [--json]` | Binaries, subcommands, hub `/health`, free-council token page, systemd units |
| `audit-agent taste [PATH...] [--llm]` | Docs/tone heuristics; `--llm` adds the free-LLM review and a receipt |

Flags shared by `scan` and `repo`:

| Flag | Effect |
|---|---|
| `--json` | Machine output on stdout (`tool`, `version`, `generated_unix`, `summary`, `reports[]`) |
| `--report FILE.md` | Write the markdown report (summary table, per-category table, findings table) |
| `--category a,b` | Run only these categories: `build`, `nonrust`, `secrets`, `license`, `git`, `docs`, `taste` |
| `--fast` | Skip the cargo gates; static Rust checks still run |
| `--fix-safe` | The only autofix: `cargo fmt --all` where the format gate fails |
| `--stack` | Append a `stack` row to the scan table |
| `--llm` | Add the free-LLM taste review per repo |
| `--major-warn` | Majors lower the score but do not fail their category |
| `--timeout SECS` | Per-command timeout for cargo gates and CLI probes (default 300) |
| `--jobs N` | Repos scanned in parallel (default 4) |

`scan` with no paths reads `$AUDIT_AGENT_PATHS` (colon-separated), then
`~/.config/audit-agent/repos.txt` (one path per line, `#` comments), then the current
directory. Exit code: `0` all pass, `1` any FAIL, `2` usage error.

## What it checks

| Category | Deterministic checks | Fails on |
|---|---|---|
| `build` | five cargo gates: `fmt --check`, `clippy -D warnings`, `test`, `doc -D warnings`, `build --release --locked`; static scan: `todo!()` stubs, command interpolation, panic-path and `unsafe` counts | blocker: any gate, timeout; major: stubs, interpolation |
| `nonrust` | lists `.py .js .ts .go .rb .sh .ps1 ...`; allows `install*`, `demo*`, `smoke*`, `build-apk*`, `fake-*` shell glue and thin Hermes UI shims (`<= 60` lines) | major: any other file with logic; minor: shim too big or calling `fetch` |
| `secrets` | regex for provider keys, PEM private-key blocks, bearer tokens; personal home paths; personal handle outside repo URLs; private persona text; on git-tracked files | blocker: keys, bearer tokens, home paths; major: handle, persona text |
| `license` | MIT LICENSE at the root, copyleft markers, README Stack and Credits, relative markdown links and image paths resolve | blocker: missing or non-MIT LICENSE; major: copyleft, missing Stack, broken links |
| `git` | worktree status, `git ls-remote origin HEAD` vs local HEAD, `.gitignore` covers `.env` and keys, committed `.env`/keys/`target/`, latest `gh run list` for HEAD | blocker: tracked secret paths; major: unpushed HEAD, CI failed, `.env` not ignored; minor: dirty tree, no run |
| `docs` | README, >= 2 badges, local hero image exists and is non-empty, 7 required sections, `docs/MANUAL*`, `CHANGELOG.md`, banned phrasing, placeholder markers, >400-char lines, duplicates, naming | blocker: README, hero missing/empty; major: badges, hero, sections, banned phrases; minor: docs files, placeholders, lines |
| `taste` | optional `--llm`: README excerpt + code-smell summary to a keyless free endpoint, then `free-council council`; receipt saved; SKIP with a note when no seat answers | major/minor from the reply, never a blocker; never blocks the run |
| `stack` | 8 binaries `--version`/`--help`, 4 subcommands, `/health` on powerkit-hub (:8788) and lobby-hub (:8790), free-council token gate (:37905), 4 systemd user units | blocker: missing binary, non-zero exit, dead endpoint, inactive unit, open token page |

Every finding carries a one-line fix. `docs/MANUAL.md` lists every code, what triggers
it, and an example.

## Score and severities

| Severity | Fails its category? | Score |
|---|---|---|
| `blocker` | always | -20 each |
| `major` | yes, unless `--major-warn` | -8 each |
| `minor` | no, warning only | -2 each |
| `info` | no, context only (test counts, panic counts, CI URL) | 0 |

Score starts at 100, subtract the penalties above, floor at 0. A repo passes when no
category is FAIL. Skipped categories (for example `git` on a non-git folder, or `taste`
without `--llm`) do not count against it. The JSON/`--report` output has the full finding
list; terminal output shows every finding too.

## Get the whole stack

Rust tools that build on each other and on Hermes Agent:

| Repo | What it does |
|---|---|
| `hermes-powerkit` | Setup, orchestration, hub on :8788, egui app, token switch |
| `littlebit-hermes-rs` | Local tiny models: packs, distillation, multi-seat runtime |
| `lobby-multiplayer-rs` | Multi-agent task board and lobby group ask |
| `free-council-rs` | Free LLM tracker, phone key page on :37905, councils |
| `lobby-hub-rs` | In-app group hub on :8790 |
| `hermes-tui-rs` | Terminal front-end for the Hermes stack |
| `researcher-loop-rs` | Free research cron that feeds findings into LittleBit |
| `audit-agent-rs` | This repo: build gates, quality and stack audit for the stack |

`audit-agent stack` checks the installed side of that table: binaries, subcommands,
hub endpoints and user units.

## Requirements

- Rust 1.80 or newer and cargo (for the build gates and to build this repo).
- git on PATH.
- `gh` on PATH, authenticated, for the CI status check (optional; reported as a skip note).
- curl and sha256sum for the prebuilt install path.
- Linux or macOS. The `stack` command expects systemd user units (`systemctl --user`).

## Tests

```sh
cargo test --locked          # 35 unit + 8 integration tests
cargo clippy --locked --all-targets -- -D warnings
RUSTDOCFLAGS='-D warnings' cargo doc --locked --no-deps --document-private-items
sh examples/demo.sh          # clean fixture must exit 0, defective fixture must exit 1
```

The integration suite builds a clean Rust repo in a temp dir (LICENSE, README with
badges and hero, git with a local origin) and expects a full pass, then a defective repo
(planted key, Python logic, no LICENSE, banned phrasing, broken link, `todo!()`) and
expects the specific failure codes. Stack checks run against fake binaries and mock HTTP
servers.

## Docs

- [docs/MANUAL.md](docs/MANUAL.md) — every command, check code, severity and example
- [ARCHITECTURE.md](ARCHITECTURE.md) — modules, data flow, how to add a check
- [CONTRIBUTING.md](CONTRIBUTING.md) — the gates a change must pass
- [SECURITY.md](SECURITY.md) — what the scanner reads and what the LLM review sends
- [CHANGELOG.md](CHANGELOG.md) and [RELEASE_NOTES.md](RELEASE_NOTES.md)

## Credits

README presentation (ASCII header, badges, hero screenshot, section order) is inspired
by [@noname-tools/noname](https://github.com/noname-tools/noname). Built as part of the
Hermes Powerkit stack.

## License

MIT. See [LICENSE](LICENSE).
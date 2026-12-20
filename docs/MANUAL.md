# audit-agent manual

Every command, every check code, its severity, and what to do about it. Codes are stable
strings: grep for them in JSON output or in a report.

## Invocation

| Command | Purpose |
|---|---|
| `audit-agent scan [PATH...]` | Full scan of each repo path, optional stack row with `--stack` |
| `audit-agent repo <PATH>` | Full scan of one repo |
| `audit-agent stack` | Stack contract checks only |
| `audit-agent taste [PATH...] [--llm]` | Docs/tone heuristics; `--llm` adds the free-LLM review |

Exit codes: `0` every report passed, `1` at least one category FAIL or a missing path, `2`
usage error (unknown category, bad flag).

`scan` with no paths resolves in this order:

1. `$AUDIT_AGENT_PATHS` — paths separated by `:`.
2. `~/.config/audit-agent/repos.txt` — one path per line, `#` starts a comment, `~/` expands.
3. the current directory.

`taste` uses the same default list.

### Flags

| Flag | Applies to | Effect |
|---|---|---|
| `--json` | scan, repo, stack, taste | JSON report on stdout; `--report` still writes markdown and logs to stderr |
| `--report FILE.md` | scan, repo, stack, taste | Write the markdown report; parent directories are created |
| `--category a,b` | scan, repo | Run only listed categories (unknown name exits 2) |
| `--fast` | scan, repo | Skip the five cargo gates; static Rust checks still run and the card says `BUILD.SKIPPED` |
| `--fix-safe` | scan, repo | When `cargo fmt --check` fails, run `cargo fmt --all` and re-record as `BUILD.FMT_FIXED`; nothing else is ever edited |
| `--stack` | scan | Append a `stack` row built from the local machine |
| `--llm` | scan, repo, taste | Add the optional free-LLM taste review (one call per repo for scan) |
| `--major-warn` | scan, repo, stack, taste | Majors lower the score but leave the category PASS |
| `--timeout SECS` | scan, repo | Per-command timeout for cargo gates and CLI probes (default 300) |
| `--jobs N` | scan | Repos scanned `N` at a time in threads (default 4; `--jobs 1` is serial) |

## Severities and score

| Severity | Fails the category | Score penalty |
|---|---|---|
| `blocker` | yes | -20 |
| `major` | yes, unless `--major-warn` | -8 |
| `minor` | no | -2 |
| `info` | no | 0 |

Score = `clamp(100 - penalties, 0, 100)`. A report passes when no category is FAIL.
Skipped categories (no Cargo.toml, no git repo, taste without `--llm`) carry no penalty.
A category whose findings are all `info` keeps its PASS summary line.

## Category `build`

Cargo roots: the repo root when it has `Cargo.toml`; otherwise nested `Cargo.toml` up to
two levels deep (for example `hub/` and `android/` in a non-workspace project). The five
gates run per package root, each with its own timeout, stdout/stderr captured to temp files
so a chatty build cannot deadlock.

| Code | Severity | Trigger | Fix |
|---|---|---|---|
| `BUILD.FMT` | blocker | `cargo fmt --all -- --check` exits non-zero; file:line from the first `Diff in ... at line N` | `cargo fmt --all` |
| `BUILD.FMT_FIXED` | info | fmt failed and `--fix-safe` reformatted the tree | commit the formatting |
| `BUILD.CLIPPY` | blocker | `cargo clippy --locked --all-targets -- -D warnings` exits non-zero; message counts `error` lines, first `--> file:line:col` attached | fix lints, `cargo clippy --fix` for machine-applicable ones |
| `BUILD.TEST` | blocker | `cargo test --locked` exits non-zero; message carries passed/failed/ignored and the first panic location | fix the failing tests |
| `BUILD.TESTS` | info | always after a test run: `N passed, N failed, N ignored in N suite(s)` | none |
| `BUILD.DOC` | blocker | `cargo doc --locked --no-deps --document-private-items` under `RUSTDOCFLAGS=-D warnings` exits non-zero | fix doc links / doc warnings |
| `BUILD.RELEASE` | blocker | `cargo build --release --locked` fails | fix the compile error |
| `BUILD.TIMEOUT` | blocker | a gate exceeded `--timeout` and was killed | raise `--timeout` or find the hang |
| `BUILD.NOCARGO` | minor | cargo is not installed or cannot spawn | install Rust, or use `--fast` |
| `BUILD.SKIPPED` | info | `--fast` used | drop `--fast` for the gates |
| `BUILD.TODO` | major | `todo!(` or `unimplemented!(` in `src/**/*.rs`; one finding per hit, 20 shown then a summary | implement it or return a typed error |
| `BUILD.UNREACHABLE` | minor | `unreachable!(` in `src` | return an error instead of panicking |
| `BUILD.PANICS` | info | always reported when any `unwrap()` / `expect(` / `panic!(` occur in `src`: totals plus the three files with the most | replace `unwrap()` on external input |
| `BUILD.UNSAFE` | info | `unsafe {`, `unsafe fn`, `unsafe impl`, `unsafe trait` in `src`: count, up to three files | document each invariant |
| `BUILD.INJECTION` | major (minor in tests/examples/benches) | `Command::new(...)` followed within 320 chars by both `.arg(` and `format!(` | pass separate `OsString` args or validate input |
| `BUILD.SHELL_INTERP` | major | `Command::new("sh"|"bash"|"zsh"|"cmd"|"powershell"|"pwsh")` with `format!(` nearby | pass fixed args instead |
| `BUILD.SHELL` | minor | `Command::new("sh"...)` without `format!(` nearby | run the program directly when possible |

Notes:

- `BUILD.PANICS` and `BUILD.UNSAFE` never fail the category; they appear in the report and
  in `--json` so a reviewer can see the numbers move.
- Test-only matches for `BUILD.INJECTION` are downgraded to minor via path (`/tests/`,
  `tests/`, `*_test.rs`, `tests.rs`, `examples/`, `benches/`, `fixtures/`, `testdata/`).
- `--locked` means a missing or stale `Cargo.lock` shows up as a `BUILD.CLIPPY`,
  `BUILD.TEST`, `BUILD.DOC` or `BUILD.RELEASE` failure with cargo's message in `detail`.
- Multi-root projects get each gate run once per package root; findings are tagged with
  the root path (`hub`, `android`) when cargo gives no file location.

Example finding:

```text
BLOCKER BUILD.CLIPPY  src/lib.rs:42  cargo clippy -D warnings failed with 1 error(s)
        fix: fix the lints (`cargo clippy --all-targets -- -D warnings`)
        | error: this `if` has identical blocks
        |  --> src/lib.rs:42:5
```

## Category `nonrust`

Walks the tree (skipping `.git`, `target`, `node_modules`, `build`, `attic`, `backups`,
`vendor`, `.venv`, `venv`, `__pycache__`) for `.py .pyw .js .mjs .cjs .ts .tsx .go .rb .sh
.bash .zsh .ps1 .pl .php .lua`.

| Code | Severity | Trigger | Fix |
|---|---|---|---|
| `NONRUST.SUSPECT` | major | any script that is not allowed glue (one finding per file, with extension and line count) | port the logic to Rust, or scope it as documented glue |
| `NONRUST.UI_SHIM` | minor | a Lobotomy Labs UI shim (`hermes/**/plugin.js`, `hermes/**/dist/index.js`) over 60 lines | move logic into the hub, keep the shim markup-only |
| `NONRUST.UI_SHIM` | info | the same shim at 60 lines or fewer (exception noted) | none |
| `NONRUST.UI_FETCH` | minor | a UI shim contains `fetch(` or `XMLHttpRequest` | embed the hub iframe instead |
| `NONRUST.GLUE` | info | summary of accepted glue scripts | none |

Allowed glue is matched on the file name: `install.sh`, `install-<x>.sh`, `install*.ps1`,
`demo.sh`, `smoke.sh`, `build-apk.sh`, `fake-<x>.sh`. Everything else in a listed language
is suspect by default: Python tools, Node helpers, deploy scripts, Makefile-driven shell
with logic.

## Category `secrets`

Runs on `git ls-files` when the target is a git repo, otherwise on the walked tree.
Binary files and files over 4 MB are skipped. At most 300 hits are kept per repo; then a
`SEC.MANY` summary is added.

| Code | Severity | Pattern | Fix |
|---|---|---|---|
| `SEC.KEY` | blocker | provider key shapes: `sk-` prefixes (20+ chars, also `sk-ant-`), `ghp_`/`gho_`/`ghs_`/`ghu_` (20+), `github_pat_`, `xox[baprs]-` Slack, `AKIA` AWS key ids, `AIza` Google, `glpat-` GitLab, PEM private-key header block | remove, rotate, load from the environment or a 0600 file |
| `SEC.BEARER` | blocker | `Bearer ` followed by 20+ token characters | read the token from the environment |
| `SEC.PATH` | blocker | `/home/<name>/`, `/Users/<name>/`, `/media/<name>/` where `<name>` is not a known generic placeholder (runner, user, you, example, someone, demo, test, dev, guest, ...) | use `~` or `$HOME`, or a placeholder path |
| `SEC.HANDLE` | major | a personal GitHub handle that is not part of `github.com/<handle>work/...` style repo URLs | use a placeholder outside repo URLs |
| `SEC.PERSONA` | major | a private assistant persona token (three-letter proper noun) as a whole word | keep persona text out of shipped repos |
| `SEC.ROLEPLAY` | major | persona roleplay phrasing: a rule-breaking model instruction, or "you are / act as / pretend to be / roleplay as" plus the persona names | remove it |
| `SEC.MANY` | major | more than 300 hits; scan truncated | clean the first 300 and re-scan |

The scanner's own source builds the sensitive literals from parts so the repo never
contains the strings it bans (`tests` cover this).

## Category `license`

Markdown parsed for links is README, `ARCHITECTURE.md`, `CONTRIBUTING.md`, `SECURITY.md`,
`CHANGELOG.md`, `RELEASE_NOTES.md` and `docs/**/*.md`. Fenced code blocks and inline code
spans are ignored for link and prose matching; line numbers stay exact.

| Code | Severity | Trigger | Fix |
|---|---|---|---|
| `LIC.MISSING` | blocker | no `LICENSE` / `LICENSE.md` / `LICENSE.txt` / `COPYING` at the root | add the MIT text |
| `LIC.COPYLEFT` | blocker | LICENSE text mentions GNU Affero / AGPL / GNU General Public | replace with MIT or justify |
| `LIC.UNKNOWN` | blocker | LICENSE present but lacks "MIT License" or the permission grant | use the MIT text |
| `LIC.RESERVED` | major | LICENSE says "All rights reserved" | remove the phrase |
| `LIC.STACK` | major | README has no heading containing "stack" | add `## Stack` or `## Get the whole stack` |
| `LIC.CREDITS` | minor | README has no `## Credits` heading and no "inspired by" line | add credits |
| `LIC.LINK` | major | relative markdown/HTML link or image target does not exist (up to 25 reported, then a count) | fix the path |
| `LIC.LINKS` | info | all relative links resolved (count) | none |

Link targets skipped: `http(s)://`, `mailto:`, `tel:`, `data:`, `#anchors`, anything with
`://`, `{`, or `$`. `/abs/path` resolves against the repo root, other targets against the
markdown file's directory. `#fragment` and `?query` are stripped before the check.

## Category `git`

Skipped with `SKIP` when the target is not a git work tree.

| Code | Severity | Trigger | Fix |
|---|---|---|---|
| `GIT.DIRTY` | minor | `git status --porcelain` is non-empty; detail lists up to six paths | commit or stash |
| `GIT.HEAD` | major | repo has no commits | make the first commit and push |
| `GIT.REMOTE` | major | `git ls-remote origin HEAD` fails or origin has no HEAD | add origin and push |
| `GIT.PUSHED` | major | local HEAD differs from origin HEAD; detail has both hashes | `git push origin HEAD` |
| `GIT.PUSHED` | info | local HEAD equals origin HEAD | none |
| `GIT.IGNORE` | major | no `.gitignore` | add `/target`, `.env`, `.env.*`, `*.key`, `*.pem` |
| `GIT.IGNORE_ENV` | major | `.gitignore` has no pattern mentioning `.env` | add `.env`, `.env.*` |
| `GIT.IGNORE_KEYS` | minor | `.gitignore` has no `*.key`/`*.pem`/`*.p12`/`*.pfx`/`id_rsa`/secret pattern | add key patterns |
| `GIT.TRACKED` | blocker | a tracked path is `.env` (except `.env.example`/`.sample`/`.template`), key material, or under `target/`; detail lists them | `git rm --cached`, rotate, ignore |
| `GIT.CI` | major | latest `gh run list --commit HEAD` conclusion is failure, cancelled, timed_out, startup_failure or action_required; detail has the run URL | fix the run and push |
| `GIT.CI` | info | CI success, in progress, or `gh` missing/unauthenticated (not checked) | none |
| `GIT.NO_CI` | minor | `gh` answered with no run for HEAD | push and let CI run |

`gh` runs with a 25 second timeout; a missing `gh` or a non-zero exit is an info note, not
a failure. In CI runners without auth this simply shows "CI status not checked".

## Category `docs`

Prose checks run over `README.md` and `docs/**/*.md` after removing fenced blocks and
inline code spans.

| Code | Severity | Trigger | Fix |
|---|---|---|---|
| `DOC.README` | blocker | no README.md (stops the other doc checks) | add a README |
| `DOC.BADGES` | major | fewer than 2 badge occurrences (`[![`, `shields.io`, `badgen`) | add status badges |
| `DOC.HERO` | major | README has no local image reference | add `docs/img/hero.png` and reference it |
| `DOC.HERO` | blocker | first local image path does not exist, or is 0 bytes | commit the image or fix the path |
| `DOC.HERO` | minor | hero image is smaller than 256 bytes | use a real screenshot |
| `DOC.SECTIONS` | major | any of About, Quick start (also Getting started / One command / Get started), Install, Stack, Requirements (also Prerequisite), Tests, License is missing as a heading (one finding lists all missing) | add the headings |
| `DOC.MANUAL` | minor | no `docs/**manual*.md` | write docs/MANUAL.md |
| `DOC.CHANGELOG` | minor | no `CHANGELOG.md` | add one section per version |
| `DOC.RELEASE_NOTES` | info | no `RELEASE_NOTES.md` | add release notes |
| `DOC.SLOP` | major | banned phrasing, one finding per phrase per file, 30 shown then a count | rewrite with a concrete claim |
| `DOC.PLACEHOLDER` | minor | placeholder markers, 20 shown then a count | replace with the real state |
| `DOC.LONGLINE` | minor | one or more lines over 400 characters (first line, count, longest) | wrap the prose |
| `DOC.DUPLICATE` | minor | a paragraph of 120+ characters appears twice in one file | delete the duplicate |
| `DOC.NAMING` | minor | `src/**/*.rs` file name is not snake_case (up to 10; `src/bin/` is exempt) | rename |

Banned phrasing list (case-insensitive; the literal list lives in code and is reproduced
here for reference only, inside a fence so this manual does not flag itself):

```text
devastating
delve / delves / delved / delving
tapestry
journey
seamless / seamlessly
unlock / unlocks / unlocked / unlocking
game-changer / game changer
robust solution
"not just X but Y"
"it's not X, but Y"
"not X, but Y"
```

Placeholder markers: `lorem ipsum`, the three-letter `todo` marker, `TBD`, `coming soon`,
`landing shortly`, `placeholder text`. Matching is case-insensitive on the prose only.

## Category `taste` (optional, `--llm`)

1. Builds one prompt: up to 3500 characters of each README plus a code-smell summary
   (src file count, lines, `unwrap()`, `expect(`, `todo!()` stubs, `panic!()`, `unsafe` counts,
   top-level entries). The prompt asks for one JSON object
   `{"verdict": "...", "findings": [{"severity","file","line","message","fix"}]}`, at most
   eight findings.
2. Tries the keyless OVHcloud endpoint
   `https://oai.endpoints.kepler.ai.cloud.ovh.net/v1/chat/completions` with
   `DeepSeek-V4.1-Flash-1017`, then `Qwen3.5-397B-A17B`, 60 second timeout, no auth.
3. Falls back to `free-council council "<prompt>" --max-seats 2 --timeout 60`.
4. Writes a receipt JSON to `${AUDIT_AGENT_RECEIPTS:-~/.local/share/audit-agent/receipts}/<unix>-<scope>.json`
   with prompt, response, source, answered flag and note.
5. If nothing answers: category `SKIP` with `TASTE.SKIPPED` info finding and the reasons.
   Never blocks the run, never fails the report.

| Code | Severity | Trigger |
|---|---|---|
| `TASTE.LLM` | major / minor / info from the reply | mapped: blocker/critical/high/major -> major; minor/low/warning/medium -> minor; everything else -> info. Never blocker |
| `TASTE.RAW` | info | the model answered but not as parseable JSON (200-char excerpt kept, receipt holds the full text) |
| `TASTE.SKIPPED` | info | no seat answered, `AUDIT_LLM_OFF` set, or no README text |

`--llm` on `scan` makes one call per repo; keep `--jobs` and the 2 RPM keyless limit in
mind. `AUDIT_LLM_OFF=1` skips the network entirely (used by tests).

## Category `stack`

Checks the machine, not a repo. Every subprocess has a timeout; every fail message names
the binary, URL or unit.

| Code | Severity | Trigger | Fix |
|---|---|---|---|
| `STACK.BIN` | blocker | a binary is not on PATH (`hermes-powerkit`, `littlebit`, `lobby`, `lobby-hub`, `free-council`, `hermes-tui`, `research-worker`, `audit-agent`) | install it; `audit-agent` falls back to its own executable path |
| `STACK.BIN` | blocker | `--version` or `--help` exits non-zero | reinstall that binary |
| `STACK.BIN` | info | both exit 0, prints the `--version` line | none |
| `STACK.CMD` | blocker | `littlebit packs verify`, `hermes-powerkit verify-models`, `hermes-powerkit doctor` or `hermes-powerkit tokens status` exits non-zero or times out (60s) | run it by hand and fix |
| `STACK.CMD` | info | the subcommand exits 0 | none |
| `STACK.HTTP` | blocker | `GET <hub>/health` does not return 2xx for powerkit-hub or lobby-hub (5s timeout) | start the service or set `AUDIT_POWERKIT_HUB` / `AUDIT_LOBBY_HUB` |
| `STACK.HTTP` | blocker | free-council-serve is unreachable or answers 5xx on `/` | start `free-council-serve` or set `AUDIT_FREE_COUNCIL` |
| `STACK.TOKEN` | blocker | `GET /t/audit-agent-invalid-token` returns 200 (token gate open) | fix the serve handler |
| `STACK.HTTP` | blocker | `AUDIT_FREE_COUNCIL_TOKEN` is set and `GET /t/<token>` is not 2xx | check the token in the unit |
| `STACK.HTTP` | info | free-council-serve answers, invalid token rejected; with the token set the page size is shown | none |
| `STACK.UNIT` | blocker | `systemctl --user is-active <unit>` is not `active` for `powerkit-hub`, `lobby-hub`, `free-council-serve`, `researcher-loop.timer`; or `systemctl` is missing | `systemctl --user start <unit> && systemctl --user enable <unit>` |

Environment overrides: `AUDIT_POWERKIT_HUB`, `AUDIT_LOBBY_HUB`, `AUDIT_FREE_COUNCIL`
(defaults `http://127.0.0.1:8788`, `:8790`, `:37905`), `AUDIT_FREE_COUNCIL_TOKEN`.

## Engine-level findings

| Code | Severity | Trigger |
|---|---|---|
| `AUDIT.MISSING` | blocker | a path passed to `scan`/`repo` does not exist; the report fails, exit 1 |
| `AUDIT.PANIC` | blocker | a scan thread panicked (defensive guard; join error becomes a failed report) |

## JSON output

```json
{
  "tool": "audit-agent",
  "version": "0.1.0",
  "generated_unix": 1790000000,
  "summary": { "targets": 2, "passed": 1, "failed": 1 },
  "reports": [
    {
      "name": "repo-a",
      "path": "/abs/path/repo-a",
      "kind": "repo",
      "score": 64,
      "passed": false,
      "categories": [
        {
          "name": "secrets",
          "status": "fail",
          "summary": "1 finding(s): 1 blocker, 0 major, 0 minor, 0 info",
          "findings": [
            {
              "code": "SEC.PATH",
              "severity": "blocker",
              "file": "src/config.rs",
              "line": 41,
              "message": "personal home path under /home/<user>/... in a shipped file",
              "fix": "use ~ or $HOME in docs and scripts, or a placeholder path",
              "detail": "...",
              "category": "secrets"
            }
          ]
        }
      ],
      "counts": { "blocker": 1, "major": 2, "minor": 3, "info": 4 },
      "notes": []
    }
  ]
}
```

`file`, `line`, `detail` and `category` are omitted when empty. `status` is `pass`,
`fail` or `skip`. `kind` is `repo`, `stack` or `taste`.

## Markdown report

`--report FILE.md` writes: a header line with timestamp, version and totals; a summary
table (`Repo | Score | BLD | NRS | SEC | LIC | GIT | DOC | TST | STK | Verdict`, columns
present only when used); then per report a category table (`Category | Status | Summary`),
a findings table (`Severity | Code | Location | Issue | Fix`) and a code block per
finding with `detail`. Pipes in names and messages are escaped.

## Worked examples

Clean fixture (see `tests/cli.rs`, also built by `examples/demo.sh`):

```text
== good-repo   PASS   100/100
   build    PASS  fmt, clippy, test, rustdoc and release build pass
   nonrust  PASS  0 non-Rust file(s) checked; only allowed glue and thin UI shims (0 suspect)
   secrets  PASS  6 file(s) scanned; no secrets, personal paths or persona text
   license  PASS  MIT LICENSE; README stack/credits present; relative links resolve
   git      PASS  clean worktree; HEAD pushed; .gitignore covers .env and keys; CI green
   docs     PASS  README badges, hero image, required sections; docs present; no slop or placeholders
```

Defective fixture:

```text
== bad-repo   FAIL   0/100
   build    FAIL  3 finding(s): 0 blocker, 1 major, 0 minor, 2 info
   nonrust  FAIL  1 finding(s): 0 blocker, 1 major, 0 minor, 0 info
   secrets  FAIL  1 finding(s): 1 blocker, 0 major, 0 minor, 0 info
   license  FAIL  4 finding(s): 1 blocker, 2 major, 1 minor, 0 info
   git      SKIP  not a git repository; git and CI hygiene skipped
   docs     FAIL  14 finding(s): 0 blocker, 8 major, 5 minor, 1 info
   findings:
     BLOCKER LIC.MISSING        LICENSE                    no LICENSE file at the repo root
             fix: add LICENSE with the MIT license text (copyright holder and year)
     BLOCKER SEC.KEY            src/main.rs:2              possible hardcoded credential or private key
             fix: remove the secret, rotate it, and load it from the environment or a 0600 file
     MAJOR   BUILD.TODO         src/main.rs:6              `todo!()` stub left in source
             fix: implement it or return a typed error; do not ship panicking stubs
     MAJOR   NONRUST.SUSPECT    tools/audit.py             non-Rust logic file (py, 5 lines) outside the allowed glue list
             fix: port it to Rust, or scope it as documented glue (install*, demo*, smoke*, build-apk*)
```

## Dogfooding

The repo's own static checks (docs, secrets, license, nonrust) run on it in CI with
`audit-agent repo . --fast --category docs,secrets,license,nonrust`; the cargo gates are
fmt, clippy, tests, rustdoc, release build, demo, shell syntax, cargo-deny and cargo-audit.

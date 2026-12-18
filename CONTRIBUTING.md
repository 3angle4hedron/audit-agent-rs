# Contributing

## Gates

A change is ready when all of these pass on a clean checkout:

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
RUSTDOCFLAGS='-D warnings' cargo doc --locked --no-deps --document-private-items
cargo build --release --locked
sh -n install.sh && sh -n examples/demo.sh
sh examples/demo.sh
cargo deny check          # optional locally, runs in CI
```

CI runs the same list (`.github/workflows/ci.yml`) plus `cargo audit`
(`.github/workflows/audit.yml`).

## Adding a check

Read "Adding a check" in [ARCHITECTURE.md](ARCHITECTURE.md). In short: stable code, one
finding shape with a one-line fix, capped repeats with a summary finding, parser unit
test, fixture coverage in `tests/cli.rs`, and a row in [docs/MANUAL.md](docs/MANUAL.md).

Rules that keep the tool honest:

- A check must be reproducible from files or command output. If it needs the network, it
  is either `stack` (local endpoints only) or the optional `taste` category.
- Never let a new check silently skip. Use `CategoryReport::skip` with a reason, or an
  `info` finding that says what was not checked.
- Fails must be real fails. If a finding is advisory, make it `minor` or `info`.
- Do not print matched secret values in findings, details or receipts. Codes and
  locations only.

## Shipped files stay public-safe

- No personal home paths: use `~`, `$HOME` or `/home/<user>/...` placeholders in docs.
- No personal handle outside `github.com/<owner>/<repo>` links.
- No private persona text, credentials or machine-specific service names in code or docs.
- Examples in docs that would trip the scanner (secret shapes, banned phrasing, banned
  markers) go inside fenced code blocks — the docs and link checks ignore fenced blocks
  and inline code spans.

## Tests

- Unit tests live next to the code (`#[cfg(test)] mod tests`) for parsers and pure logic.
- `tests/cli.rs` drives the built binary: a clean fixture repo must score 100 and exit 0;
  a defective fixture must fail with specific codes; stack checks run against fake
  binaries and mock HTTP servers; `AUDIT_LLM_OFF=1` proves the taste category skips
  without touching the network.
- Fixtures are created in the system temp dir per test and removed at the end. Do not
  commit binary fixtures or keys; assemble secret-shaped strings at run time.

## Style

- Rust 2021, `rustfmt` with `max_width = 120`, clippy clean at `-D warnings`.
- `run_timeout` for every child process; never `Command::output()` without a timeout in
  check code.
- Plain, short messages. One sentence for the finding, one sentence for the fix.
- Commits: `feat:`, `fix:`, `docs:`, `test:`, `chore:` with a short imperative summary.

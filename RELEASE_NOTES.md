# audit-agent 0.1.0

First release.

## What it is

One Rust binary that audits repos and the local stack: cargo build gates, static Rust
logic checks, non-Rust logic detection, secrets and privacy scan, license and link
checks, git/CI hygiene, docs and taste heuristics, stack contracts, and an optional
free-LLM taste review.

## Commands

```sh
audit-agent scan PATH... [--json] [--report FILE.md] [--category a,b] [--fast]
audit-agent repo PATH
audit-agent stack [--json]
audit-agent taste PATH... [--llm]
```

Exit 0 when every report passes, 1 when any category fails, 2 on usage error.

## Checks

- `build`: fmt, clippy `-D warnings`, tests, rustdoc `-D warnings`, release build
  `--locked`; stubs, interpolation, panic-path and unsafe counts.
- `nonrust`: only install/demo/smoke glue and thin Lobotomy Labs UI shims pass.
- `secrets`: provider keys, bearer tokens, home paths, handle, persona text.
- `license`: MIT, copyleft markers, Stack/Credits, relative links resolve.
- `git`: clean tree, HEAD pushed, `.gitignore`, committed secrets, CI status for HEAD.
- `docs`: badges, hero image, required sections, banned phrasing, placeholders, long
  lines, duplicates, naming.
- `taste`: optional LLM review with receipts; SKIP when no seat answers.
- `stack`: binaries, subcommands, `/health` endpoints, token gate, systemd units.

## Install

```sh
sh install.sh
```

or `cargo install --path . --locked`, or the prebuilt Linux x86_64 release asset.

## Verified in this release

- `cargo fmt --all -- --check`, clippy `-D warnings`, 35 unit + 8 integration tests,
  rustdoc `-D warnings`, release build, `sh -n install.sh`, `sh -n examples/demo.sh`.
- `sh examples/demo.sh`: clean fixture passes (exit 0), defective fixture fails (exit 1).
- `audit-agent stack` on the development machine: 8 binaries, 4 subcommands, 3 endpoints
  and 4 systemd user units checked.

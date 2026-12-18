# Security

## What the scanner reads

`audit-agent` is read-only. For the paths you pass it reads source files, markdown,
`LICENSE`, `.gitignore`, `Cargo.toml` and git metadata (`git ls-files`,
`git status`, `git ls-remote`, `git rev-parse`). It never writes into a repo. The only
write is `--report FILE.md` to the path you give, and `--fix-safe` which runs
`cargo fmt --all` (formatting only) where the format gate failed.

Subprocesses it may run: `cargo fmt`, `cargo clippy`, `cargo test`, `cargo doc`,
`cargo build --release`, `git`, `gh`, and with `stack`: the eight stack binaries, `systemctl
--user is-active`, and HTTP GETs to the three local hub endpoints.

## Secrets handling

- Secret-shaped matches are reported by code, file and line only. The matched value is
  never echoed in terminal output, markdown, JSON or receipts.
- The scanner's own source assembles the literals it bans (`sk-`-style keys, persona
  names, the personal handle) from parts, so its repository never contains a string that
  trips its own secret scan.
- `--json` and `--report` contain finding messages and command detail lines. Treat a
  report as internal if a gate's `detail` captured command output from your build.

## Network use

| Feature | Destination | What is sent |
|---|---|---|
| `stack` | `AUDIT_POWERKIT_HUB`, `AUDIT_LOBBY_HUB`, `AUDIT_FREE_COUNCIL` (default localhost ports 8788, 8790, 37905) | plain GET requests |
| `taste --llm`, `scan --llm` | `https://oai.endpoints.kepler.ai.cloud.ovh.net/v1/chat/completions` (keyless) then `free-council council` | up to 3500 characters of each README, sample file paths, and code-smell counts. No source bodies, no environment variables, no credentials |
| `git` | `git ls-remote origin` (the repo's own remote), `gh run list` (GitHub API) | normal git/gh protocol |

Two keyless models are tried in order (60 second timeout each), then `free-council` with
at most two seats. Every attempt writes a receipt JSON under
`${AUDIT_AGENT_RECEIPTS:-~/.local/share/audit-agent/receipts}/` containing the prompt and
the reply; receipts can hold README text, so keep the directory private (`0700`).

Set `AUDIT_LLM_OFF=1` to disable the LLM path entirely. No API keys are read, stored or
forwarded by this tool.

## Failure behaviour

- Every child process has a hard timeout (`--timeout`, 60s for stack subcommands, 5s for
  HTTP probes, 25s for `git ls-remote`/`gh`). On timeout the child is killed and a
  `BUILD.TIMEOUT` or `STACK.*` finding is recorded.
- A thread panic becomes a failed report (`AUDIT.PANIC`); the process still exits 1 with
  JSON intact.
- Malformed `gh` JSON, missing `gh`, or an unreachable remote produce info notes, not
  crashes.

## Reporting a vulnerability

Open a private security advisory on the GitHub repository
(`Security` tab, "Report a vulnerability") rather than a public issue. Include the
command, the input that triggers it, and the expected versus actual behavior. This tool
runs on developer machines and CI; findings about path traversal in `--report`, command
injection in check code, or anything that leaks secret values are the ones that matter
most.

## Supported versions

Only the latest `0.1.x` release is supported with fixes.

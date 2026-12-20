# Changelog

## 0.1.0

First release.

- `scan`, `repo`, `stack`, `taste` commands; `--json`, `--report`, `--category`, `--fast`,
  `--fix-safe`, `--stack`, `--llm`, `--major-warn`, `--timeout`, `--jobs`.
- Category `build`: `cargo fmt`, `clippy -D warnings`, `test`, `rustdoc -D warnings`,
  `build --release --locked` gates with timeouts and parsed output; static scan for
  stubbed `todo!()`/`unimplemented!()`, `unreachable!()`, command interpolation smells,
  panic-path counts and `unsafe` counts.
- Category `nonrust`: script inventory, glue allowlist, Lobotomy Labs UI shim exception.
- Category `secrets`: provider keys, bearer tokens, personal home paths, personal handle
  outside repo URLs, private persona/roleplay text; tracked files preferred.
- Category `license`: MIT LICENSE check, copyleft markers, README Stack/Credits, relative
  link resolution across README and docs.
- Category `git`: worktree, push state vs `origin`, `.gitignore`, committed secrets,
  latest `gh run list` for HEAD.
- Category `docs`: badges, local hero image, required sections, banned phrasing,
  placeholders, long lines, duplicated paragraphs, source naming.
- Category `taste` (`--llm`): keyless OVHcloud models then `free-council council`,
  receipts, honest SKIP when no seat answers.
- Category `stack`: eight binaries, four subcommands, three HTTP endpoints with token-gate
  probe, four systemd user units.
- Score 0-100, blocker/major/minor/info severities, markdown and JSON output.
- Integration suite: clean fixture passes 100/100, defective fixture fails with expected
  codes, mock stack passes with fake binaries and mock HTTP servers.

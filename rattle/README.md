# audit-agent Rattle core

The pure scoring and verdict decisions of `audit-agent` live here as a Rattle
core (`core/src/main.rt`, Rust dialect) with a Rust twin in
`twin/src/policy.rs`. Both speak the `POL1` wire and must answer every line
identically.

## Slice

Moved to Rattle: the severity model (`penalty`, `fails` under `major_warn`,
the LLM severity mapping that never yields Blocker), a category's status and
summary from its finding severities, a repo's score / passed / counts from its
categories, and the three-letter category code.

Stays in Rust: finding construction and sorting, file walking and scans, cargo
gates, network calls and receipts, rendering, and CLI wiring. `src/model.rs` and
`src/report.rs` call the twin for these decisions; the Rattle binary is the
parallel core and the differential oracle.

## Wire

One request line on stdin, one response line on stdout, exit 0 (errors are
`ERR <kind>` lines). Fields are tab-separated and ASCII-only:

```text
POL1<TAB>penalty<TAB><severity>                    -> <points>
POL1<TAB>fails<TAB><severity><TAB><0|1>            -> <0|1>
POL1<TAB>from_llm<TAB><text>                       -> <severity>
POL1<TAB>category<TAB><0|1><TAB><ok_summary><TAB><sev,sev,...> -> <pass|fail><TAB><summary>
POL1<TAB>finalize<TAB><status:sev,sev;...>         -> <score><TAB><passed><TAB><blocker><TAB><major><TAB><minor><TAB><info>
POL1<TAB>code<TAB><name>                           -> <CODE>
```

`status` is `pass`, `fail` or `skip`; a `fail` category fails the repo. Empty
lists are allowed (`category` with an empty list, `finalize` with an empty
string). Unknown severity/status/flag, wrong arity, missing newline, trailing
newline, a non-ASCII byte and an oversize input each return their `ERR` line.

## Build and check

```bash
RATTLE_HOME=~/.local/share/rattle-toolchain/rattle-main/rattle bash rattle/check.sh
```

`build.sh` runs `rattle build --unproved` (no proof is checked; this carries no
theorem) and emits the static x86-64 Linux binary `rattle/build/audit-policy-rattle`.
`check.sh` builds it and the twin binary, then runs:

- `tests/policy_vectors.rs`: the 80 pinned rows of `vectors/policy-v1.tsv`
  through the in-process twin, the twin binary and the Rattle binary, plus the
  oversize case.
- `tests/policy_differential.rs`: a deterministic 1200-case randomized sweep;
  twin, twin binary and Rattle binary must return byte-identical responses.

Without `AUDIT_POLICY_RATTLE_BIN` the tests fall back to the in-process twin
only (or fail when `AUDIT_POLICY_REQUIRE_RATTLE=1`).

Built with `--unproved`: no proof is claimed.

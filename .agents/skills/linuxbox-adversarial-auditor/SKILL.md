---
name: linuxbox-adversarial-auditor
description: >-
  Guides read-only adversarial (red-team) and structural architecture audits of LinuxBox with
  literal-proof requirements, epistemic honesty (NOT VERIFIED), anti-test-theater checks, and a
  quantitative 0-100 score across domains D01-D10. Use when asked to audit, score, or review the
  whole repository.
---

# LinuxBox Adversarial Auditor

Start from the null hypothesis that hidden violations and structural defects exist.

## Rules
1. **Read-only**: do not edit, format, or create files in the repo; `git status --porcelain` must match at start and end; leave no `__pycache__`/`.pyc`.
2. **No live hardware mutation**: no flashing, GPIO pokes, or destructive SSH/ADB commands. Read-only OBS/SSH/ADB diagnostics only if explicitly authorized.
3. **Literal proof**: every finding cites `path:line` or exact command output; a bare search never proves behavior without reading the code.
4. **Epistemic honesty**: anything not executed goes under `NOT VERIFIED`.
5. **Token economy**: at most 2-3 read-only subagents with compact tables (`ID | severity | file:line | proof | impact`); use one scratch script (outside the repo) for LOC, Python inventory, crate DAG, `unsafe`/`unwrap`/`sleep` counts, non-English markers, and CRLF.
6. **Dual host**: run gates sequentially in `pwsh` or `bash` with an isolated `CARGO_TARGET_DIR`; never require WSL.

## Procedure
1. Read `AGENTS.md`, then only the skills needed per domain.
2. Run the gates from `linuxbox-ssot-deploy` plus `cargo check/clippy` for `armv7`, `aarch64`, `x86_64` musl targets.
3. Score each domain with the rubric in [references/audit-rubric-d01-d10.md](./references/audit-rubric-d01-d10.md).
4. Save the report as an artifact: scorecard, architecture map, findings catalog, literal gate output, `NOT VERIFIED`, prioritized remediation plan. Wait for approval before fixing anything.

# Casendex — resource case management

Copyright 2026 Roy Woods. Licensed under the Apache License, Version 2.0 (see [LICENSE](LICENSE)).
**Non-clinical / research use only — not a medical device. Synthetic data only; do not use with real PHI or patient data.**

A Python/SQLite service for case-management analytics: care pathways with expected length of
stay, cost and reimbursement; cases (optionally initialised from a pathway); daily planned and
actual resource items; case notes; variance reasons; and an expected-vs-actual variance report.
Includes both a Python reference implementation and a verified Rust port (`rust/`).

* Money is exact: integer cents in storage, decimal strings (`"1234.50"`) in the API.
* Length of stay uses one midnight-count formula for open and discharged cases.
* Per-actor bearer tokens (`read`/`write`/`admin`); audit actor from the token; reads audited.

## Quick start

```bash
python -m venv .venv && . .venv/bin/activate
python -m pip install --require-hashes -r requirements/dev-requirements.txt
export PYTHONPATH=src
python -m casendex create-token --actor cm1 --role write   # printed once
python -m casendex serve                                   # http://127.0.0.1:8081
```

Web UI: `python -m casendex ui` (loopback by default) · [Web UI spec](docs/WEB_UI.md) · user manual also as
[DOCX](docs/USER_MANUAL.docx).

Rust port (same API, UI and SQLite file): `cd rust && cargo build --release`. The binary is `casendex`. Parity: `cargo run --bin parity`. See [docs/PARITY_REPORT.md](docs/PARITY_REPORT.md).

Docs: [User manual](docs/USER_MANUAL.md) · [Developer spec](docs/DEVELOPER_SPEC.md) ·
[Requirements](docs/REQUIREMENTS.md) · [Security analysis](docs/SECURITY_ANALYSIS.md) ·
[Provenance](docs/PROVENANCE.md) · [Changelog](CHANGELOG.md)

Development gate: `ruff check . && python -m pytest && scripts/scan.sh`.

## AI access (read-only, advisory)

An MCP server and a web chat can answer questions about this data without changing it:
`python -m casendex.ai mcp` (stdio) or `python -m casendex.ai web` (http://127.0.0.1:8765). The model
backend is any OpenAI-compatible endpoint, local models included, and is off by default. See
[docs/AI_ACCESS.md](docs/AI_ACCESS.md) for setup, the tool list and the security model.

**AI kill switch.** AI access is off unless `REPO_AI_ENABLED=1` is set, and `REPO_AI_DISABLED=1` always forces it off, even when a model, URL or API key is configured. When it is off, the AI command exits (code 3) before touching the database or any model, no MCP tools or chat routes exist, and the application runs normally without the AI dependencies. To remove AI entirely, see [Remove AI access entirely](docs/AI_ACCESS.md#remove-ai-access-entirely).

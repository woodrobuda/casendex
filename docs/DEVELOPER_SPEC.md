# Casendex developer specification

Copyright 2026 Roy Woods. Licensed under the Apache License, Version 2.0.

## 1. Architecture

`casendex.api.Handler` (shared `core.JSONHandler`) → `casendex.service.RCM` (shared
`core.SQLiteStore`) → SQLite. `money.py` holds all decimal arithmetic. `core.py` is byte-identical
across the four active repositories.

## 2. Data model

| Table | Columns |
|---|---|
| `pathways` | `pathway_id`, `name` UNIQUE, `description`, `expected_los`, `expected_{charges,fixed_cost,variable_cost,reimbursement}_cents`, `active`, `created_at` |
| `pathway_items` | `item_id`, `pathway_id`, `day`, `department`, `category`, `item`, `quantity_milli`, `unit_cost_cents`, `cost_type` |
| `cases` | `case_id`, `case_code` UNIQUE, `patient_code`, names, `admission_date`, `discharge_date`, `drg`, `payor_code`, `case_manager`, `pathway_id`, `estimated_los`, `estimated_*_cents`, `actual_charges_cents`, `actual_fixed_cents`, `actual_variable_cents`, `chief_complaint`, `location`, `status`, timestamps |
| `actual_items` | `item_id`, `case_id`, `service_date`, `day`, `department`, `category`, `item`, `quantity_milli`, `unit_cost_cents`, `amount_cents`, `cost_type`, `recorded_by`, `created_at` |
| `case_notes` | `note_id`, `case_id`, `author`, `note`, `created_at` |
| `variance_reasons` | `reason_id`, `case_id`, `metric`, `reason`, `author`, `created_at` |
| `api_tokens`, `audit_log` | core |

API views convert `*_cents` columns to decimal strings without the suffix and `quantity_milli`
to `quantity`.

## 3. Calculation rules

* `amount_cents = round_half_up(quantity_milli × unit_cost_cents / 1000)`.
* Case actual totals are running sums of `amount_cents` per cost type.
* `length_of_stay(admit, discharge, as_of) = max(0, (discharge or as_of or today) − admit)` days.
* Reimbursement has no actual source yet (`actual: null`).

## 4. Extension points

* Actual reimbursement feed: add a column/table and populate `variance.reimbursement.actual`.
* Pathway day-by-day plan comparison (planned vs actual items per day) — data is stored; report not built.
* Case-manager scoping of reads (currently role-based only).
* Pathway deactivation/versioning (`active` flag exists; no endpoint).

## 5. Rust port

The Rust build lives in `rust/`. The binary is `casendex`. It uses axum, tokio, tower-http, sqlx with SQLite, `rust_decimal` for money and variance, minijinja for the server-rendered UI, and clap. Python sources stay in place. Parity is `cargo run --bin parity` from `rust/`; the source-commit row checks `git diff --quiet <sha> HEAD -- src/casendex tests` and does not compare HEAD SHAs. See [PARITY_REPORT.md](PARITY_REPORT.md).

```bash
cd rust && cargo fmt --all -- --check && cargo clippy --all-targets -- -D warnings && cargo test && cargo run --bin parity
```

## 6. Build, test, scan

```bash
python -m pip install --require-hashes -r requirements/dev-requirements.txt
ruff check . && python -m pytest && scripts/scan.sh
```

Tests: `test_money.py` (cents, thousandths, rounding, LOS), `test_service.py` (pathways, estimates
inheritance, validation, exact variance, open-case LOS, audit, limits), `test_api.py`,
`test_core.py`, `test_cli.py`.

## 7. Web UI

The server-rendered web console (`webui.py` core, `web.py` pages, `web_bridge.py` in-process API bridge,
`ui` CLI sub-command) is specified in [WEB_UI.md](WEB_UI.md). UI tests: `test_web_ui.py`, `test_webui_core.py`.

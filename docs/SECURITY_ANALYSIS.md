# Casendex security analysis

Copyright 2026 Roy Woods. Licensed under the Apache License, Version 2.0. Analysis date 2026-11-13 (America/New_York).

## 1. Findings and resolutions

| ID | Sev. | Finding (ZIP E evaluation) | Resolution |
|---|---|---|---|
| E-8 | Med | Connection leak, unbounded body, spoofable actor, unaudited reads | **Fixed** via shared core; `test_connections_are_closed`, `test_auth_roles_and_flow`, `test_reads_audited` |
| E-11 | Low | Float money; LOS inconsistency | **Fixed**; `test_money.py` |
| E-12 | Low | No CI/tests/lint; unpinned base image | **Fixed** |
| (new) | Low | Variance reasons not audited | **Fixed**; `test_variance_reason_audited` |
| (new) | Low | Unbounded case listing | **Fixed** (limit ≤ 1000) |
| (new) | Low | Dynamic column name in UPDATE (`f"UPDATE cases SET {col}..."`) | **Removed**; three fixed statements |
| E-5 | High | Casendex default password, built-in account bypass, weak hash | **Not carried**; no Casendex code; no user accounts in this service |

## 2. Residual risks

| Risk | Rating | Note |
|---|---|---|
| Case names/codes/complaints unencrypted at rest | Medium | Encrypted volume; synthetic data only |
| Any `read` token can read all cases (no case-manager scoping) | Medium | Issue tokens narrowly; scoping is an extension point |
| No rate limiting; tokens do not expire | Low-Med | Proxy rate limit; rotate tokens |
| Calculations not validated against an institution's rules | n/a (functional) | Research use only |
| Docker image not built here | Info | |

## 5. Local scan results

Run with `scripts/scan.sh` on 2026-11-13 (America/New_York) against commit
`891b16c0b471546761b9a3a599b5def78e86956b` (the initial import). Raw outputs are in `docs/scan-results/`;
`SUMMARY.json` is machine-readable.

| Tool | Version | Result |
|---|---|---|
| pytest | 9.2.0 (Python 3.13.5; also run on 3.10.22) | 50 passed, 0 failed |
| Ruff | 0.17.5 (rules E,F,W,I,B,S,UP) | All checks passed! |
| Gitleaks | 8.21.2 | history: 1 commit(s), 0 findings; working tree: 0 findings |
| Semgrep | 1.184.0 (p/python, p/secrets, p/security-audit) | 238 rules, 0 findings, 0 errors |
| OSV-Scanner | 1.9.2 | no issues across 77 locked packages (10 + 67); 6 reviewed exceptions (below) |
| Syft | 1.18.1 | SBOM `sbom.cdx.json`, CycloneDX 1.6, 80 components |

**Reviewed OSV exceptions** (`osv-scanner.toml`, expire 2027-02-13): GHSA-5h93-6whr-6q8j,
GHSA-84m7-p3x7-pcfv, GHSA-rwrf-2pqf-9j8j, GHSA-w4fh-qvv9-3v23 (mcp 1.29.0) and GHSA-mf5v-w3w3-f6cg,
GHSA-xcq7-p3pf-p88h (opentelemetry-api 1.37.0). Both are exact pins of the Semgrep CLI and appear
only in `requirements/ci-tools-requirements.txt`; they are not runtime or development
dependencies of this project and are not exercised by `semgrep scan`. **No runtime or dev
dependency has a known vulnerability.**

Not run locally: GitHub Actions itself (no repository exists yet), Docker image build/scan (no
Docker in the build environment).


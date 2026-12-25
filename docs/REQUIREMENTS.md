# Casendex requirements

Copyright 2026 Roy Woods. Licensed under the Apache License, Version 2.0.

| ID | Requirement | Status | Verified by |
|---|---|---|---|
| F-1 | Pathways with expected LOS/financials and planned items | done | test_service |
| F-2 | Cases with optional pathway-initialised estimates | done | test_service |
| F-3 | Record actual resource items updating actual totals | done | test_service, test_api |
| F-4 | Case notes and variance reasons | done | test_service |
| F-5 | Variance report (LOS, charges, fixed, variable, reimbursement) | done | test_service, test_api |
| F-6 | Discharge a case | done | test_api |
| F-7 | VB forms, Jet import descriptors, Crystal Reports, coding screens | out of scope | — |
| F-8 | Planned-vs-actual by day report | not started | — |
| Q-1 | Exact money (no floats) | done | test_money |
| Q-2 | Consistent LOS for open/discharged cases | done | test_money |
| S-1 | Per-actor tokens with roles; actor from token | done | test_api |
| S-2 | Reads and variance reasons audited | done | test_service |
| S-3 | Connections closed; body cap; bounded lists | done | test_core, test_service |
| S-4 | TLS option; non-loopback plain HTTP refused | done | test_core, test_cli |
| S-5 | Encryption at rest | not provided | — |
| N-1 | Python 3.10–3.13, stdlib only at runtime | done | CI matrix |

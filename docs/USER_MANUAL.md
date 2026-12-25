# Casendex user manual

Copyright 2026 Roy Woods. Research and non-clinical use only. Synthetic data only.

> All names, record numbers, messages and other values in this manual and its screenshots are synthetic examples generated for demonstration. They do not describe real people.

This manual covers the web console first, then (appendix) the API and command-line reference.

## Contents

1. Getting started and sign-in
2. Navigation
3. Role-based use cases
4. Workflow use cases
5. Errors and troubleshooting
6. Security and privacy
7. AI kill switch
8. Glossary
9. Appendix: API, command line and administration reference

## 1. Getting started and sign-in

The Casendex web console shows clinical pathways, patient cases and expected-versus-actual
variance. It runs on the same computer as the service and is started by your operator:

```bash
python -m casendex create-token --actor analyst1 --role read   # read | write | admin; printed once
python -m casendex ui                 # http://127.0.0.1:8091 (this computer only)
```

The Rust binary serves the same console and the same API. Build it from `rust/` with `cargo build --release`. The binary name is `casendex`.

```bash
casendex create-token --actor analyst1 --role read
casendex ui            # http://127.0.0.1:8091
casendex serve         # JSON API on http://127.0.0.1:8081
```

1. Open the address your operator gives you (by default `http://127.0.0.1:8091`).
2. Paste your **API access token** and choose **Sign in**. Treat the token like a password.
3. You arrive at the **Overview**: open and discharged case counts, pathways, and shortcuts.
4. Choose **Sign out** when you finish. Sessions end after 15 minutes idle, after 8 hours, or when your
   token is revoked or your role changes.

![Figure: Sign-in page](images/ui/01-login.png)

## 2. Navigation

The top bar shows the product name, the pages your role can use, who you are signed in as, and **Sign out**. A yellow banner reminds you that the system holds synthetic data only. Pages adapt to narrow screens and follow your system's light or dark setting. Press Tab once on any page to reveal a **Skip to content** link.

| Menu item | What it shows | Who sees it |
|---|---|---|
| Overview | Case and pathway counts and shortcuts | All roles |
| Cases | Case list by status; open a case for its variance, resources, reasons and notes | All roles |
| Pathways | Pathway list and each pathway's expected length of stay, costs and planned items | All roles (creating: write and admin) |
| Variance report | Expected versus actual for up to 100 recent cases, filtered by status and manager | All roles |
| Audit trail | The latest 200 audit events | admin |

![Figure: Overview](images/ui/02-analyst-overview.png)

## 3. Role-based use cases

Roles are assigned outside the UI by an administrator. The UI enforces the same rules as the API on the server: hidden menu items are a convenience, not the protection.

| Action | read | write | admin |
|---|---|---|---|
| View cases, pathways, variance report | yes | yes | yes |
| Create cases and pathways | no | yes | yes |
| Record resources, variance reasons, notes | no | yes | yes |
| Discharge (note + confirmation) | no | yes | yes |
| Audit trail | no | no | yes |

### Revenue-cycle analyst (role `read`)

**Can see**

- Overview, cases, pathways and the variance report
- Each case's variance table, actual resources, variance reasons and notes

**Can do**

- Run and filter the variance report
- Recalculate an open case's length of stay as of a chosen date

**Denied**

- Creating cases or pathways, recording resources, reasons or notes, and discharging (forms are hidden; the server answers 403)
- The audit trail (403)

![Figure: An analyst opening New case is refused](images/ui/08-analyst-cannot-write.png)

### Case manager (role `write`)

**Can see**

- Everything an analyst sees

**Can do**

- Create cases and pathways
- Record actual resources (items, quantities, unit costs)
- Document variance reasons per metric and add case notes
- Discharge a case with a date, a required discharge note and an explicit confirmation

**Denied**

- The audit trail (403)

![Figure: Case list for a case manager](images/ui/09-case-manager-cases.png)

### Auditor (role `admin`, read of the audit trail)

An auditor uses the administrator token to open **Audit trail**. The page lists the latest 200 events: time, actor, action, entity and detail keys. Record values such as patient names are not written into audit details. The auditor does not change cases from this page.

### Administrator (role `admin`)

**Can see**

- Everything a case manager sees
- The audit trail

**Can do**

- Everything a case manager can do

**Denied**

- Token management stays on the command line

![Figure: Audit trail](images/ui/18-admin-audit.png)

## 4. Workflow use cases

Each workflow below is an end-to-end example with synthetic data. Screenshots were taken from a local demo of this branch.

### Revenue-cycle analyst runs a variance report

*Who:* a revenue-cycle analyst (role `read`)

1. Choose **Variance report**. Every recent case is listed with expected and actual length of stay and the charges, fixed-cost and variable-cost variance. Red pills are over plan, green pills under plan. Open cases count length of stay up to today.

![Figure: Variance report for all cases](images/ui/03-analyst-variance-report.png)

2. Narrow the report: choose **Status: discharged** (and optionally a case manager) and **Run report**. The filters are part of the address, so the filtered report can be bookmarked.

![Figure: Report filtered to discharged cases](images/ui/04-analyst-report-filtered.png)

3. Choose case **SYN-1001** to see why it is over plan: length of stay 5 days against 3 expected, the resources actually recorded, and the documented reason (*delayed discharge awaiting rehab bed*).

![Figure: Case variance with resources and documented reasons](images/ui/05-analyst-case-variance.png)

4. Open **Pathway #1** to compare with the plan: expected length of stay, costs and planned items by day.

![Figure: Pathway detail](images/ui/07-analyst-pathway-detail.png)

### Case manager records resources, explains variance and discharges

*Who:* a case manager (role `write`)

1. Open **Cases**, then the open case **SYN-1002**.
2. Under **Record a resource**, enter the day, department, item, quantity and unit cost (here 2 PT sessions at $150 on day 3) and choose **Add resource**.

![Figure: Recording a resource](images/ui/11-record-resource.png)

3. The resource appears under *Actual resources* and the variance table updates.

![Figure: Resource recorded](images/ui/12-resource-recorded.png)

4. Under **Document a variance reason**, choose the metric (*Resource use*) and write the reason.

![Figure: Documenting a variance reason](images/ui/13-variance-reason.png)

![Figure: Variance reason added](images/ui/14-variance-reason-added.png)

5. When the patient leaves, enter the discharge date and a discharge note, tick the confirmation box and choose **Discharge case**. The note is saved as a case note; the case moves to *discharged*.

![Figure: Discharge with note and confirmation](images/ui/15-discharge-confirm.png)

![Figure: Discharged case](images/ui/16-discharged.png)

### Dark mode

![Figure: Variance report in dark mode](images/ui/03-analyst-variance-report-dark.png)

## 5. Errors and troubleshooting

| What you see | What it means and what to do |
|---|---|
| "That change conflicts with existing data" (409) | A case or pathway code is already in use, or the case was already discharged. Choose another code or reload the case. |
| A money or quantity field is rejected (400) | Use plain numbers such as `150` or `150.25`; dates use the format YYYY-MM-DD. |
| Reimbursement shows "not tracked" | Actual reimbursement is not recorded by the service; only the expected value from the pathway is shown. |
| You are sent back to the sign-in page | Your session ended: 15 minutes without activity, 8 hours in total, sign-out, a server restart, or your token was revoked or your role changed. Sign in again. |
| "Your form expired or was not sent from this site" (403) | The page was open too long, you signed in again in another tab, or the form was submitted from another site. Reload the page and repeat the action. |
| "Tick the confirmation box" or "A reason is required" (400) | Consequential actions need the confirmation box ticked and, where shown, a written reason. Nothing was changed. |
| "Not permitted" (403) | Your role does not include this page or action. The navigation only shows what your role can use; ask an administrator if you need more access. |
| "Not found" (404) for a record you expected | The record does not exist or is outside what you are allowed to see. The UI deliberately does not say which, so record ids cannot be probed. |
| "Too many attempts" (429) on sign-in | More than 10 sign-in attempts from your address in a minute. Wait a minute and try again. |
| "Invalid Host header" (400) | The UI was opened under a host name it was not started with. Use the address your administrator gave you (default http://127.0.0.1:<port>). |
| "Something went wrong" (500) | An unexpected error. No details are shown or logged with record values; tell your administrator the time it happened. |

## 6. Security and privacy

* Sign-in sessions are held on the server. Your browser only keeps a random session cookie that scripts
  cannot read (`HttpOnly`, `SameSite=Strict`, and `Secure` when served over HTTPS).
* Every form carries an anti-forgery (CSRF) token, and cross-site submissions are refused.
* Pages run no JavaScript at all. A strict Content Security Policy blocks scripts, framing and remote
  content; all styling is served locally.
* Every value shown is escaped, so text typed into a record cannot run as code in someone else's browser.
* Every record you open is authorized on the server for your role (and, where relevant, your tenant,
  ownership or care relationship). Changing a number in the address bar does not reveal other records.
* Server logs record only the method, the page name and the status code: no record values, names,
  free text or credentials.
* By default the UI listens only on this computer (127.0.0.1). Wider access requires TLS and an explicit
  list of allowed host names.

## 7. AI kill switch

The web UI does not use AI. It never imports or calls the optional AI access layer, and it works the same whether AI access is enabled or disabled. The AI kill switch is unchanged: AI access is **off unless `REPO_AI_ENABLED=1`**, and **`REPO_AI_DISABLED=1` always turns it off**, even when a model URL, model name or API key is configured. With AI disabled, every page and workflow in this manual works exactly as described. See [AI_ACCESS.md](AI_ACCESS.md).

## 8. Glossary

| Term | Meaning |
|---|---|
| Pathway | A planned course of care with expected length of stay, costs, reimbursement and items by day |
| Case | One admission of a (synthetic) patient, optionally linked to a pathway |
| LOS | Length of stay in days; open cases count to today or the date you choose |
| Variance | Actual minus expected; positive (red) is over plan |
| Variance reason | A documented explanation for a variance on one metric |
| DRG / payor | Diagnosis-related group and payer code recorded on the case |
| Resource | An actual item used on a case, with quantity, unit cost and cost type |

## 9. Appendix: API, command line and administration reference

This appendix is the reference manual for the service behind the web UI.

Copyright 2026 Roy Woods. Licensed under the Apache License, Version 2.0. Research and non-clinical use only; synthetic data only.

### 1. Concepts

* **Pathway** — a template of expected LOS, charges, fixed/variable cost, reimbursement and
  planned day-by-day resource items.
* **Case** — one admission: codes, dates, DRG, payor, case manager, optional pathway, estimates,
  running actual totals, status (`open`, `discharged`, `closed`).
* **Actual item** — resource use with quantity (≤ 3 decimals) × unit cost (≤ 2 decimals) =
  amount (rounded half-up to the cent), typed `fixed`, `variable` or `charge`; it adds to the
  case's matching actual total.
* **Variance** — expected vs actual per metric. LOS is the number of midnights between admission
  and discharge, or between admission and `as_of` (default today) while open.

### 2. Configuration and administration

| Setting | How | Default |
|---|---|---|
| Database | `--database` or `CASENDEX_DATABASE` | `casendex.sqlite3` |
| Bind / TLS | `serve --host --port --tls-cert --tls-key --behind-tls-proxy` | `127.0.0.1:8081` |
| Tokens | `create-token --actor NAME --role read|write|admin`, `list-tokens`, `revoke-token ID` | |

### 3. API

Bodies are JSON objects (max 1 MiB). Amounts may be sent as numbers or strings with at most two
decimals; responses return strings. `Authorization: Bearer <token>` on every call except `/health`.

| Method | Path | Role | Notes |
|---|---|---|---|
| GET | `/health` | none | |
| GET | `/pathways` | read | active pathways |
| POST | `/pathways` | write | `name`, `expected_los`, `expected_charges`, `expected_fixed_cost`, `expected_variable_cost`, `expected_reimbursement`, `items[]` |
| GET | `/pathways/{id}` | read | includes items |
| GET | `/cases?status=&case_manager=&limit=` | read | newest admission first, limit ≤ 1000 |
| POST | `/cases` | write | `case_code`*, `admission_date`*, optional codes, names, `discharge_date`, `drg`, `payor_code`, `case_manager`, `pathway_id`, `estimated_*`, `chief_complaint`, `location`, `status` |
| GET | `/cases/{id}` | read | |
| POST | `/cases/{id}/discharge` | write | `discharge_date` |
| POST | `/cases/{id}/actual-items` | write | `item`*, `quantity`, `unit_cost`, `cost_type`, `day`, `department`, `category`, `service_date` |
| POST | `/cases/{id}/notes` | write | `note` (author = token actor) |
| POST | `/cases/{id}/variance-reasons` | write | `metric` (`los`, `charges`, `fixed_cost`, `variable_cost`, `reimbursement`, `resource`), `reason` |
| GET | `/cases/{id}/variance?as_of=YYYY-MM-DD` | read | |
| GET | `/audit?entity_type=&entity_id=&limit=` | admin | |

Example (synthetic):

```bash
curl -s -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"name":"Synthetic Surgery","expected_los":4,"expected_charges":"15000","items":[{"day":0,"item":"Operating room","quantity":2,"unit_cost":"700"}]}' \
  http://127.0.0.1:8081/pathways
```

Status codes: 400 invalid, 401 token, 403 role, 404 unknown, 405 method, 409 duplicate code,
413 body too large.

### 4. Docker

`docker compose up --build -d`; create tokens with
`docker compose exec casendex python -m casendex --database /data/casendex.sqlite3 create-token --actor cm1 --role write`.

---

Copyright 2026 Roy Woods. Synthetic example data only.

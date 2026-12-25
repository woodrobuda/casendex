# Casendex web UI: developer specification

Copyright 2026 Roy Woods. Research and non-clinical use only. Synthetic data only.

## 1. Scope and clean-room statement

A server-rendered console for pathways, cases, actual resources and expected-versus-actual variance over the existing Casendex API. Standard library only: no new runtime dependencies.

The UI was designed new on top of the existing API. No legacy layouts, screen dumps, or form definitions were copied or consulted; the visual design uses a clean, server-rendered HTML/CSS design system.

## 2. Architecture

`casendex.webui` is the shared UI core; `casendex.web.WebUI` defines the pages and calls the API route table in-process through `ApiBridge` as the signed-in principal, so validation, role checks and audit are the API's. Variance numbers come from the API's `GET /cases/{id}/variance` (with an optional `as_of` date); the report calls it for up to 100 recent cases.

## 3. Files

| Path | Purpose |
|---|---|
| src/casendex/webui.py | Shared UI core |
| src/casendex/web.py | Pages and `create_ui` |
| src/casendex/web_bridge.py | In-process API bridge |
| src/casendex/cli.py | `ui` sub-command |
| tests/test_web_ui.py, tests/test_webui_core.py | Page, flow, authorization and security tests |
| docs/USER_MANUAL.md, docs/USER_MANUAL.docx, docs/images/ui/ | End-user manual and screenshots |

## 4. Pages and routes

| Method | Path | Minimum role | API used | Purpose |
|---|---|---|---|---|
| GET | / | read | GET /cases, GET /pathways | Overview |
| GET | /pathways, /pathways/{id} | read | GET /pathways[/{id}] | Pathway list and detail |
| GET/POST | /pathways/new | write | POST /pathways | Create pathway |
| GET | /cases?status= | read | GET /cases | Case list |
| GET/POST | /cases/new | write | POST /cases | Create case |
| GET | /cases/{id}[?as_of=] | read | GET /cases/{id}, GET /cases/{id}/variance | Case detail |
| POST | /cases/{id}/resources | write | POST /cases/{id}/actual-items | Record resource |
| POST | /cases/{id}/variance-reasons | write | POST /cases/{id}/variance-reasons | Variance reason |
| POST | /cases/{id}/notes | write | POST /cases/{id}/notes | Case note |
| POST | /cases/{id}/discharge | write | POST /cases/{id}/discharge, notes | Discharge (confirm + note) |
| GET | /reports/variance?status=&case_manager= | read | GET /cases, variance per case | Variance report |
| GET | /audit | admin | GET /audit | Audit trail |

## 5. Running

```bash
python -m casendex create-token --actor cm1 --role write
python -m casendex ui    # 127.0.0.1:8091
```

## 6. Security controls

| Control | Implementation |
|---|---|
| Authentication | Sign-in with an API token (`create-token`), compared in constant time; server-side session |
| Sessions | In-memory, random 256-bit id, rotated at sign-in; idle 15 min, absolute 8 h; revalidated against the token store on every request (revoked token or changed role ends the session) |
| Cookie | `ui_session`, `HttpOnly; SameSite=Strict; Path=/`, plus `Secure` under TLS |
| Authorization | Every page declares a minimum role; every object is fetched through the API route table as the signed-in principal, so object-level checks and audit are the API's |
| CSRF | Per-session token in every POST form, `hmac.compare_digest`; `Sec-Fetch-Site`/`Origin` same-origin checks (`Origin: null` accepted only with `Sec-Fetch-Site: same-origin`) |
| XSS | Escape-by-default renderer (`Markup` only for trusted fragments), no JavaScript, strict CSP |
| Headers | CSP `default-src 'none'; style-src 'self'; img-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'`, nosniff, DENY, no-referrer, no-store, COOP, CORP, Permissions-Policy, HSTS under TLS |
| Input | `application/x-www-form-urlencoded` only, 64 KB cap, PUT/DELETE refused (405) |
| Abuse | Sign-in limited to 10 attempts per minute per client address |
| Host | Host header allow-list (loopback names by default, `--allowed-host` to add) |
| Bind | 127.0.0.1 by default; a non-loopback bind needs TLS (`--tls-cert/--tls-key`) or `--behind-tls-proxy`, and `--allowed-host` |
| Logging | Method, route name and status only; never values, query strings, form fields or tokens |
| Errors | Generic messages; validation messages only for 400; no stack traces to the browser |
| Confirmation | Consequential actions require a ticked confirmation box and (where the API can store it) a written reason; the actor comes from the session, never from the form |

## 7. Design system and accessibility

* One local stylesheet (`ui.css`): CSS custom properties, light and dark themes via `prefers-color-scheme`, system font stack, no web fonts, images or remote assets.
* Colour pairs meet WCAG 2.1 AA contrast (4.5:1 text, 3:1 UI components); visible `:focus-visible` outline; skip link; landmarks (`header`, `nav`, `main`, `footer`); every input has a `<label>`; tables have captions and `scope` on header cells; status is never conveyed by colour alone.
* Responsive: wrapping app bar, cards and grids collapse to one column, wide tables scroll inside `.table-wrap`; `prefers-reduced-motion` honoured; print styles hide navigation and forms.
* No JavaScript framework and no JavaScript at all, so the CSP has no `script-src`.

## 8. Testing

`python -m pytest` runs the existing suite plus `tests/test_web_ui.py` (every page, the analyst and case manager flows, read/write/admin negatives, unknown-id handling, escaping) and `tests/test_webui_core.py`.

## 9. Extending the UI

Register pages with `ui.page(...)`, call the API via `self.call(...)`, use `confirm_reason=True` for consequential actions and add a negative authorization test for every new write.

## 10. AI kill switch

The web UI does not use AI. It never imports or calls the optional AI access layer, and it works the same whether AI access is enabled or disabled. The AI kill switch is unchanged: AI access is **off unless `REPO_AI_ENABLED=1`**, and **`REPO_AI_DISABLED=1` always turns it off**, even when a model URL, model name or API key is configured. With AI disabled, every page and workflow in this manual works exactly as described. See [AI_ACCESS.md](AI_ACCESS.md).

## 11. Residual risks and known gaps

* Sessions are in memory and single-process; sign-in uses API tokens, not single sign-on.
* The variance report computes per case (up to 100 cases); very large deployments need a paged report endpoint.
* Actual reimbursement is not tracked by the API, so its variance is blank.

## 12. User documentation

The end-user manual is [USER_MANUAL.md](USER_MANUAL.md); `USER_MANUAL.docx` is generated from it with the screenshots embedded. Screenshots live in `docs/images/ui/`.

---

Copyright 2026 Roy Woods.

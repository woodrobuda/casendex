# Copyright 2026 Roy Woods
# Research and non-clinical use only. Synthetic data only.
"""Frozen Python reference for the casendex parity harness. Stdlib only."""

from __future__ import annotations

import http.client
import json
import re
import tempfile
import threading
from datetime import date
from pathlib import Path

from casendex import core, service
from casendex.api import Handler
from casendex.core import build_server, make_handler
from casendex.money import fmt, line_cents, to_cents, to_milli
from casendex.service import RCM, length_of_stay
from casendex.web import create_ui
from casendex.webui import build_ui_server

FIXED = "2026-01-15T12:00:00+00:00"
CSRF_RE = re.compile(r'name="csrf" value="([^"]+)"')


def _freeze() -> None:
    core.utc_now = lambda: FIXED  # noqa: E731
    service.utc_now = lambda: FIXED  # noqa: E731


def _http(port: int, method: str, path: str, body: dict | None, token: str | None) -> tuple[int, object]:
    raw = None if body is None else json.dumps(body).encode()
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        headers = {}
        if token:
            headers["Authorization"] = "Bearer " + token
        if raw is not None:
            headers["Content-Type"] = "application/json"
        conn.request(method, path, body=raw, headers=headers)
        response = conn.getresponse()
        payload = response.read()
        parsed = json.loads(payload) if payload else None
        return response.status, parsed
    finally:
        conn.close()


def _ui_get(port: int, path: str, cookie: str | None) -> tuple[int, str]:
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        headers = {"Host": f"127.0.0.1:{port}"}
        if cookie:
            headers["Cookie"] = cookie
        conn.request("GET", path, headers=headers)
        response = conn.getresponse()
        return response.status, response.read().decode()
    finally:
        conn.close()


def _ui_post(port: int, path: str, form: dict[str, str], cookie: str | None) -> tuple[int, str | None]:
    body = "&".join(f"{k}={v}" for k, v in form.items()).encode()
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        headers = {
            "Host": f"127.0.0.1:{port}",
            "Content-Type": "application/x-www-form-urlencoded",
            "Content-Length": str(len(body)),
        }
        if cookie:
            headers["Cookie"] = cookie
        conn.request("POST", path, body=body, headers=headers)
        response = conn.getresponse()
        response.read()
        return response.status, response.getheader("Set-Cookie")
    finally:
        conn.close()


def main() -> None:
    _freeze()
    root = Path(tempfile.mkdtemp(prefix="rcm-py-parity-"))
    rcm = RCM(root / "rcm.sqlite3")
    pathway = rcm.create_pathway(
        {
            "name": "Knee <b>replacement</b>",
            "expected_los": 3,
            "expected_charges": "9000.00",
            "expected_fixed_cost": "2000",
            "expected_variable_cost": "3000",
            "expected_reimbursement": "7000",
            "items": [{"day": 0, "item": "Pre-op labs", "quantity": 1, "unit_cost": "120.00"}],
        },
        "seed",
    )
    case = rcm.create_case(
        {
            "case_code": "SYN-001",
            "first_name": "Ola",
            "last_name": "Venn",
            "admission_date": "2026-01-10",
            "pathway_id": pathway["pathway_id"],
            "case_manager": "cm-ada",
            "estimated_variable_cost": "1000",
            "estimated_los": 3,
        },
        "cm1",
    )
    cid = case["case_id"]
    for _ in range(3):
        rcm.add_actual(
            cid,
            {"item": "Synthetic supply", "quantity": "1", "unit_cost": "0.10", "cost_type": "variable"},
            "cm1",
        )
    rcm.add_actual(cid, {"item": "Room", "quantity": "2.5", "unit_cost": "100.00", "cost_type": "fixed"}, "cm1")
    rcm.add_actual(cid, {"item": "Charge", "unit_cost": "50", "cost_type": "charge"}, "cm1")
    rcm.discharge(cid, "2026-01-14", "cm1")
    report = rcm.variance(cid, "cm1")
    api = build_server(make_handler(Handler, rcm), "127.0.0.1", 0)
    threading.Thread(target=api.serve_forever, daemon=True).start()
    write = rcm.create_token("write-user", "write")
    read = rcm.create_token("read-user", "read")
    health, _ = _http(api.server_address[1], "GET", "/health", None, None)
    unauth, _ = _http(api.server_address[1], "GET", "/cases", None, None)
    created_status, created = _http(
        api.server_address[1], "POST", "/cases", {"case_code": "HTTP-1", "admission_date": "2026-01-01"}, write
    )
    forbidden, _ = _http(
        api.server_address[1], "POST", "/cases", {"case_code": "HTTP-2", "admission_date": "2026-01-01"}, read
    )
    ui = build_ui_server(create_ui(rcm), "127.0.0.1", 0)
    threading.Thread(target=ui.serve_forever, daemon=True).start()
    login_status, set_cookie = _ui_post(ui.server_address[1], "/login", {"token": read}, None)
    cookie = set_cookie.split(";", 1)[0] if set_cookie else None
    ui_status, pathways_html = _ui_get(ui.server_address[1], "/pathways", cookie)
    _, report_html = _ui_get(ui.server_address[1], "/reports/variance", cookie)
    _, case_html = _ui_get(ui.server_address[1], f"/cases/{cid}", cookie)
    audit = [
        {"actor": e["actor"], "action": e["action"], "entity_type": e["entity_type"], "details": e["details"]}
        for e in rcm.audit_events(limit=100)
    ]
    api.shutdown()
    ui.shutdown()
    variance = report["variance"]
    out = {
        "pathway_charges": pathway["expected_charges"],
        "pathway_item_qty": pathway["items"][0]["quantity"],
        "inherited_los": case["estimated_los"],
        "inherited_fixed": case["estimated_fixed_cost"],
        "explicit_charges_kept": case["estimated_charges"],
        "variable_actual": variance["variable_cost"]["actual"],
        "variable_variance": variance["variable_cost"]["variance"],
        "fixed_actual": variance["fixed_cost"]["actual"],
        "charges_actual": variance["charges"]["actual"],
        "los": variance["los"],
        "reimbursement_actual": variance["reimbursement"]["actual"],
        "half_up": line_cents(to_milli("2.5", "q"), to_cents("0.03", "c")),
        "fmt_negative": fmt(-5),
        "los_formula": length_of_stay("2026-01-10", "2026-01-14"),
        "open_los": length_of_stay("2026-01-10", None, date(2026, 1, 14)),
        "http_health": health,
        "http_unauth": unauth,
        "http_created": created_status,
        "http_forbidden": forbidden,
        "http_case_code": None if not isinstance(created, dict) else created.get("case_code"),
        "ui_login": login_status,
        "ui_status": ui_status,
        "ui_escaped": "<b>replacement</b>" not in pathways_html and "&lt;b&gt;" in pathways_html,
        "ui_report": "SYN-001" in report_html and "Variance by case" in report_html,
        "ui_variance_heading": "Expected versus actual" in case_html,
        "ui_read_only": "/discharge" not in case_html,
        "csrf_present": bool(CSRF_RE.search(case_html)),
        "audit": audit,
        "edges": _edges(),
    }
    print(json.dumps(out, sort_keys=True))


def _raises(fn) -> bool:
    try:
        fn()
    except Exception:
        return True
    return False


def _edges() -> dict:
    root = Path(tempfile.mkdtemp(prefix="rcm-edge-"))
    rcm = RCM(root / "e.sqlite3")
    bad_money = _raises(lambda: rcm.create_pathway({"name": "P", "expected_charges": "-1"}, "c"))
    bad_date = _raises(lambda: rcm.create_case({"case_code": "X", "admission_date": "nope"}, "c"))
    rcm.create_case({"case_code": "D", "admission_date": "2026-01-01"}, "c")
    duplicate = _raises(lambda: rcm.create_case({"case_code": "D", "admission_date": "2026-01-01"}, "c"))
    missing = _raises(lambda: rcm.get_case(99, "c"))
    bad_metric = False
    case = rcm.create_case({"case_code": "M", "admission_date": "2026-01-01"}, "c")
    bad_metric = _raises(lambda: rcm.add_variance_reason(case["case_id"], "bogus", "x", "c"))
    return {
        "bad_money": bad_money,
        "bad_date": bad_date,
        "duplicate_case": duplicate,
        "missing_case": missing,
        "bad_metric": bad_metric,
    }


if __name__ == "__main__":
    main()

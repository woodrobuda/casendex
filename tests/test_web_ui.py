# Copyright 2026 Roy Woods
"""Casendex web console: pages, flows, role checks and negative tests (synthetic data only)."""
from __future__ import annotations

import importlib
import sys

import pytest

from casendex.web import create_ui
from casendex.webui import build_ui_server
from uiclient import UIClient, start


@pytest.fixture()
def env(rcm):
    tokens = {r: rcm.create_token(f"{r}-analyst", r) for r in ("read", "write", "admin")}
    pathway = rcm.create_pathway({"name": "Knee <b>replacement</b>", "expected_los": 3, "expected_charges": "9000.00",
                                  "expected_fixed_cost": "2000", "expected_variable_cost": "3000",
                                  "items": [{"day": 0, "item": "Pre-op labs", "quantity": 1, "unit_cost": "120.00"}]},
                                 "seed")
    case = rcm.create_case({"case_code": "SYN-001", "first_name": "Ola", "last_name": "Venn",
                            "admission_date": "2026-11-01", "pathway_id": pathway["pathway_id"],
                            "case_manager": "cm-ada"}, "seed")
    server = start(build_ui_server(create_ui(rcm), "127.0.0.1", 0))
    yield {"c": UIClient(server), "t": tokens, "rcm": rcm, "pid": pathway["pathway_id"], "cid": case["case_id"]}
    server.shutdown()
    server.server_close()


def test_overview_lists_counts(env):
    c = env["c"]
    c.login(env["t"]["read"])
    status, text, _ = c.get("/")
    assert status == 200 and "Open cases" in text and "/reports/variance" in text


def test_pathway_list_and_detail_escape_values(env):
    c = env["c"]
    c.login(env["t"]["read"])
    _, text, _ = c.get("/pathways")
    assert "Knee &lt;b&gt;replacement&lt;/b&gt;" in text and "<b>replacement</b>" not in text
    status, text, _ = c.get(f"/pathways/{env['pid']}")
    assert status == 200 and "Pre-op labs" in text and "$120.00" in text


def test_create_pathway_with_resources(env):
    c = env["c"]
    c.login(env["t"]["write"])
    assert c.get("/pathways/new")[0] == 200
    status, _, headers = c.post("/pathways/new", {
        "name": "Hip pathway", "expected_los": "4", "expected_charges": "8000", "expected_fixed_cost": "0",
        "expected_variable_cost": "0", "expected_reimbursement": "7000",
        "items": "0 | Lab | Pre-op | CBC | 1 | 25.50 | variable\n1 | PT | Rehab | Session | 2 | 80 | charge"},
        csrf_from="/pathways/new")
    assert status == 303
    pid = int(headers["Location"].rsplit("/", 1)[1])
    assert len(env["rcm"].get_pathway(pid, "t")["items"]) == 2
    assert c.post("/pathways/new", {"name": "Bad", "items": "only|three|parts"}, csrf_from="/pathways/new")[0] == 400


def test_case_flow_resource_reason_note_and_discharge(env):
    c = env["c"]
    c.login(env["t"]["write"])
    page = f"/cases/{env['cid']}"
    status, text, _ = c.get(page)
    assert status == 200 and "Expected versus actual" in text and "Discharge" in text
    assert c.post(f"{page}/resources", {"item": "MRI", "quantity": "1", "unit_cost": "1500.00",
                                        "cost_type": "variable", "day": "1"}, csrf_from=page)[0] == 303
    assert c.post(f"{page}/variance-reasons", {"metric": "variable_cost", "reason": "Unplanned imaging"},
                  csrf_from=page)[0] == 303
    assert c.post(f"{page}/notes", {"note": "Family meeting held"}, csrf_from=page)[0] == 303
    assert c.post(f"{page}/discharge", {"discharge_date": "2026-11-06"}, csrf_from=page)[0] == 400  # no confirm
    assert env["rcm"].get_case(env["cid"], "t")["status"] == "open"
    assert c.post(f"{page}/discharge", {"discharge_date": "2026-11-06", "confirm": "yes", "reason": "Goals met"},
                  csrf_from=page)[0] == 303
    report = env["rcm"].variance(env["cid"], "t")
    assert report["case"]["status"] == "discharged" and report["variance"]["los"]["variance"] == 2
    assert any("Goals met" in n["note"] for n in report["variance"]["notes"])
    _, text, _ = c.get(page)
    assert "Unplanned imaging" in text and "MRI" in text and "+2" in text


def test_create_case_and_list_filters(env):
    c = env["c"]
    c.login(env["t"]["write"])
    status, _, headers = c.post("/cases/new", {"case_code": "SYN-002", "admission_date": "2026-11-05",
                                               "pathway_id": str(env["pid"]), "case_manager": "cm-bo"},
                                csrf_from="/cases/new")
    assert status == 303
    _, text, _ = c.get("/cases?case_manager=cm-bo")
    assert "SYN-002" in text and "SYN-001" not in text
    assert c.get("/cases?status=bogus")[0] == 400
    assert c.post("/cases/new", {"case_code": "SYN-003", "admission_date": "not-a-date"},
                  csrf_from="/cases/new")[0] == 400


def test_variance_report(env):
    c = env["c"]
    c.login(env["t"]["read"])
    status, text, _ = c.get("/reports/variance")
    assert status == 200 and "SYN-001" in text and "Variance by case (1)" in text
    assert c.get("/reports/variance?status=closed")[1].count("SYN-001") == 0


def test_read_role_is_view_only(env):
    c = env["c"]
    c.login(env["t"]["read"])
    page = f"/cases/{env['cid']}"
    text = c.get(page)[1]
    assert "/resources" not in text and "/discharge" not in text
    assert c.get("/cases/new")[0] == 403 and c.get("/pathways/new")[0] == 403
    for path, form in ((f"{page}/resources", {"item": "x"}), (f"{page}/notes", {"note": "x"}),
                       (f"{page}/variance-reasons", {"metric": "los", "reason": "x"}),
                       (f"{page}/discharge", {"discharge_date": "2026-11-02", "confirm": "yes", "reason": "x"}),
                       ("/cases/new", {"case_code": "X", "admission_date": "2026-11-01"})):
        assert c.post(path, form, csrf_from=page)[0] == 403
    assert env["rcm"].get_case(env["cid"], "t")["status"] == "open"
    assert c.get("/audit")[0] == 403


def test_unknown_objects_404(env):
    c = env["c"]
    c.login(env["t"]["write"])
    assert c.get("/cases/999999")[0] == 404
    assert c.get("/pathways/999999")[0] == 404
    assert c.post("/cases/999999/notes", {"note": "x"}, csrf_from="/cases")[0] == 404


def test_admin_audit_page(env):
    c = env["c"]
    c.login(env["t"]["admin"])
    status, text, _ = c.get("/audit")
    assert status == 200 and "create_case" in text and "Venn" not in text


def test_ui_works_with_ai_disabled(env, monkeypatch):
    monkeypatch.setenv("REPO_AI_DISABLED", "1")
    for name in [m for m in sys.modules if m.startswith("casendex.ai")]:
        monkeypatch.delitem(sys.modules, name)
    importlib.reload(importlib.import_module("casendex.web"))
    env["c"].login(env["t"]["read"])
    assert env["c"].get("/cases")[0] == 200
    assert not any(m.startswith("casendex.ai") for m in sys.modules)


def test_cli_ui_defaults():
    from casendex.cli import build_parser
    args = build_parser().parse_args(["ui"])
    assert args.host == "127.0.0.1" and args.port == 8091

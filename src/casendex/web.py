# Copyright 2026 Roy Woods
"""Casendex web console: pathways, cases, resources and expected-versus-actual variance reports.

Clean-room, server-rendered design (no JavaScript). Every data access goes through the existing JSON API route
table via :class:`ApiBridge`, so roles (read < write < admin), validation and audit are the API's. Sign in
with an API bearer token from ``casendex create-token``. See docs/WEB_UI.md.
"""
from __future__ import annotations

import sqlite3
from typing import Any

from . import webui as ui
from .api import Handler
from .core import BadRequest, Forbidden, NotFound, parse_int
from .service import CASE_STATUSES, RCM, VARIANCE_METRICS
from .web_bridge import ApiBridge

DEFAULT_UI_PORT = 8091
METRIC_LABELS = {"los": "Length of stay", "charges": "Charges", "fixed_cost": "Fixed cost",
                 "variable_cost": "Variable cost", "reimbursement": "Reimbursement", "resource": "Resource use"}
COST_TYPES = (("variable", "Variable cost"), ("fixed", "Fixed cost"), ("charge", "Charge"))
REPORT_LIMIT = 100


def _money(value: Any) -> str:
    return "-" if value in (None, "") else f"${value}"


def _signed(value: Any) -> ui.Markup:
    if value in (None, ""):
        return ui.Markup("-")
    text = str(value)
    negative = text.startswith("-")
    zero = text.strip("-0.") == ""
    css = "ok" if negative or zero else "bad"
    return ui.render("<span class=\"pill {css}\">{v}</span>", css=css, v=("" if negative else "+") + text)


class WebUI(ApiBridge):
    def __init__(self, service: RCM) -> None:
        super().__init__(service, Handler)

    @staticmethod
    def _id(request: ui.Request, key: str) -> int:
        return parse_int(request.params[key], key, 1)

    # -- overview -------------------------------------------------------------------------------------------
    def home(self, request: ui.Request) -> tuple[str, ui.Markup]:
        user = request.user
        cases = self.call(user, "GET", "/cases", {"limit": "1000"})
        pathways = self.call(user, "GET", "/pathways")
        counts = {s: sum(1 for c in cases if c["status"] == s) for s in ("open", "discharged", "closed")}
        stats = ui.join([
            ui.render("<div class=\"stat\"><span class=\"value\">{n}</span><span class=\"label\">Open cases</span> "
                      "{go}</div>", n=counts["open"], go=ui.link("/cases", "View", status="open")),
            ui.render("<div class=\"stat\"><span class=\"value\">{n}</span><span class=\"label\">Discharged</span> "
                      "{go}</div>", n=counts["discharged"], go=ui.link("/cases", "View", status="discharged")),
            ui.render("<div class=\"stat\"><span class=\"value\">{n}</span><span class=\"label\">Active pathways"
                      "</span> {go}</div>", n=len(pathways), go=ui.link("/pathways", "View")),
            ui.render("<div class=\"stat\"><span class=\"value\">&#8599;</span><span class=\"label\">Variance "
                      "report</span> {go}</div>", go=ui.link("/reports/variance", "Open")),
        ])
        return "Resource case management", ui.render(
            "<p>Plan care with pathways (expected days, resources and costs), track cases against them, record "
            "actual resources, and review expected-versus-actual variance with documented reasons.</p>"
            "<div class=\"stats\">{s}</div>", s=stats)

    # -- pathways -------------------------------------------------------------------------------------------
    def pathways(self, request: ui.Request) -> tuple[str, ui.Markup]:
        rows = self.call(request.user, "GET", "/pathways")
        add = ui.link("/pathways/new", "New pathway") if request.user.has("write") else ui.Markup("")
        return "Pathways", ui.render("<p>{add}</p>{t}", add=add, t=ui.table(
            ["Pathway", "Expected LOS (days)", "Expected charges", "Expected fixed", "Expected variable",
             "Expected reimbursement"],
            [[ui.link(f"/pathways/{p['pathway_id']}", p["name"]), p["expected_los"], _money(p["expected_charges"]),
              _money(p["expected_fixed_cost"]), _money(p["expected_variable_cost"]),
              _money(p["expected_reimbursement"])] for p in rows], caption=f"Active pathways ({len(rows)})"))

    def pathway(self, request: ui.Request) -> tuple[str, ui.Markup]:
        p = self.call(request.user, "GET", f"/pathways/{self._id(request, 'pathway_id')}")
        summary = ui.definition_list([("Description", p["description"]), ("Expected length of stay",
                                                                          f"{p['expected_los']} days"),
                                      ("Expected charges", _money(p["expected_charges"])),
                                      ("Expected fixed cost", _money(p["expected_fixed_cost"])),
                                      ("Expected variable cost", _money(p["expected_variable_cost"])),
                                      ("Expected reimbursement", _money(p["expected_reimbursement"]))])
        items = ui.table(["Day", "Department", "Category", "Resource", "Quantity", "Unit cost", "Cost type"],
                         [[i["day"], i["department"], i["category"], i["item"], i["quantity"], _money(i["unit_cost"]),
                           i["cost_type"]] for i in p["items"]], caption="Planned resources")
        return f"Pathway: {p['name']}", ui.join([summary, items])

    def pathway_form(self, request: ui.Request) -> tuple[str, ui.Markup]:
        inner = ui.join([
            ui.text_input("name", "Pathway name", required=True, maxlength=120),
            ui.textarea("description", "Description", maxlength=2000),
            ui.text_input("expected_los", "Expected length of stay (days)", "0", "number", maxlength=4),
            ui.render("<div class=\"grid2\"><div>{a}</div><div>{b}</div><div>{c}</div><div>{d}</div></div>",
                      a=ui.text_input("expected_charges", "Expected charges ($)", "0", maxlength=16),
                      b=ui.text_input("expected_fixed_cost", "Expected fixed cost ($)", "0", maxlength=16),
                      c=ui.text_input("expected_variable_cost", "Expected variable cost ($)", "0", maxlength=16),
                      d=ui.text_input("expected_reimbursement", "Expected reimbursement ($)", "0", maxlength=16)),
            ui.textarea("items", "Planned resources: one per line as day | department | category | resource | "
                                 "quantity | unit cost | variable, fixed or charge", maxlength=20000),
        ])
        return "New pathway", ui.render("<div class=\"card\">{f}</div>",
                                        f=ui.post_form(request, "/pathways/new", inner, "Create pathway"))

    @staticmethod
    def _parse_items(text: str) -> list[dict[str, Any]]:
        items = []
        for number, line in enumerate((text or "").splitlines(), 1):
            if not line.strip():
                continue
            parts = [p.strip() for p in line.split("|")]
            if len(parts) != 7:
                raise BadRequest(f"resource line {number} must have 7 parts separated by |")
            day, dept, cat, item, qty, cost, kind = parts
            items.append({"day": day or 0, "department": dept, "category": cat, "item": item, "quantity": qty or 1,
                          "unit_cost": cost or 0, "cost_type": kind or "variable"})
        return items

    def pathway_create(self, request: ui.Request) -> ui.Response:
        f = request.form
        body = {k: f.get(k, "") for k in ("name", "description")}
        body["expected_los"] = f.get("expected_los") or 0
        for k in ("charges", "fixed_cost", "variable_cost", "reimbursement"):
            body[f"expected_{k}"] = f.get(f"expected_{k}") or 0
        body["items"] = self._parse_items(f.get("items", ""))
        created = self.call(request.user, "POST", "/pathways", body=body)
        request.flash(f"Pathway '{created['name']}' created.")
        return ui.redirect(f"/pathways/{created['pathway_id']}")

    # -- cases ----------------------------------------------------------------------------------------------
    def cases(self, request: ui.Request) -> tuple[str, ui.Markup]:
        status = request.query.get("status", "")
        manager = request.query.get("case_manager", "")[:64]
        if status and status not in CASE_STATUSES:
            raise ui.UIError(400, "Unknown case status.")
        rows = self.call(request.user, "GET", "/cases", {"status": status, "case_manager": manager, "limit": "200"})
        filt = ui.get_form("/cases", ui.join([
            ui.select("status", "Status", [("", "Any"), *((s, s.title()) for s in sorted(CASE_STATUSES))], status),
            ui.text_input("case_manager", "Case manager", manager, maxlength=64)]), "Filter")
        add = ui.link("/cases/new", "New case") if request.user.has("write") else ui.Markup("")
        return "Cases", ui.render("<div class=\"toolbar\">{f}</div><p>{add}</p>{t}", f=filt, add=add, t=ui.table(
            ["Case", "Patient", "Admitted", "Discharged", "Pathway", "Case manager", "Status"],
            [[ui.link(f"/cases/{c['case_id']}", c["case_code"]), f"{c['first_name']} {c['last_name']}".strip(),
              c["admission_date"], c["discharge_date"] or "", c["pathway_id"] or "", c["case_manager"], c["status"]]
             for c in rows], caption=f"Cases ({len(rows)})"))

    def case_form(self, request: ui.Request) -> tuple[str, ui.Markup]:
        pathways = self.call(request.user, "GET", "/pathways")
        inner = ui.join([
            ui.render("<div class=\"grid2\"><div>{a}</div><div>{b}</div><div>{c}</div><div>{d}</div><div>{e}</div>"
                      "<div>{f}</div><div>{g}</div><div>{h}</div></div>",
                      a=ui.text_input("case_code", "Case code", required=True, maxlength=64),
                      b=ui.text_input("patient_code", "Patient code (synthetic)", maxlength=64),
                      c=ui.text_input("first_name", "First name", maxlength=80),
                      d=ui.text_input("last_name", "Last name", maxlength=80),
                      e=ui.text_input("admission_date", "Admission date", kind="date", required=True, maxlength=10),
                      f=ui.text_input("case_manager", "Case manager", request.user.actor, maxlength=64),
                      g=ui.text_input("drg", "DRG", kind="number", maxlength=4),
                      h=ui.text_input("payor_code", "Payor code", maxlength=32)),
            ui.select("pathway_id", "Pathway (sets expected values)",
                      [("", "None"), *((str(p["pathway_id"]), p["name"]) for p in pathways)]),
            ui.text_input("chief_complaint", "Chief complaint", maxlength=500),
            ui.text_input("location", "Location", maxlength=80),
        ])
        return "New case", ui.render("<div class=\"card\">{f}</div>",
                                     f=ui.post_form(request, "/cases/new", inner, "Create case"))

    def case_create(self, request: ui.Request) -> ui.Response:
        f = request.form
        body = {k: f.get(k, "") for k in ("case_code", "patient_code", "first_name", "last_name", "admission_date",
                                          "case_manager", "drg", "payor_code", "pathway_id", "chief_complaint",
                                          "location")}
        body = {k: v for k, v in body.items() if v != "" or k in ("case_code", "admission_date")}
        created = self.call(request.user, "POST", "/cases", body=body)
        request.flash(f"Case {created['case_code']} created.")
        return ui.redirect(f"/cases/{created['case_id']}")

    def case(self, request: ui.Request) -> tuple[str, ui.Markup]:
        case_id = self._id(request, "case_id")
        as_of = request.query.get("as_of") or None
        report = self.call(request.user, "GET", f"/cases/{case_id}/variance", {"as_of": as_of or ""})
        c, v = report["case"], report["variance"]
        summary = ui.definition_list([
            ("Patient", f"{c['first_name']} {c['last_name']}"
                        + (f" ({c['patient_code']})" if c["patient_code"] else "")), ("Status", c["status"]),
            ("Admitted", c["admission_date"]), ("Discharged", c["discharge_date"] or "not yet"),
            ("Pathway", ui.link(f"/pathways/{c['pathway_id']}", f"Pathway #{c['pathway_id']}")
             if c["pathway_id"] else "none"),
            ("DRG / payor", f"{c['drg'] or '-'} / {c['payor_code'] or '-'}"), ("Case manager", c["case_manager"]),
            ("Chief complaint", c["chief_complaint"]), ("Location", c["location"])])
        variance = self._variance_table(v)
        actual = ui.table(["Day", "Service date", "Department", "Category", "Resource", "Quantity", "Unit cost",
                           "Amount", "Type", "Recorded by"],
                          [[i["day"], i["service_date"] or "", i["department"], i["category"], i["item"],
                            i["quantity"], _money(i["unit_cost"]), _money(i["amount"]), i["cost_type"],
                            i["recorded_by"]] for i in v["actual_items"]], caption="Actual resources")
        reasons = ui.table(["When (UTC)", "Metric", "Reason", "By"],
                           [[ui.when(r["created_at"]), METRIC_LABELS.get(r["metric"], r["metric"]), r["reason"],
                             r["author"]]
                            for r in v["variance_reasons"]], caption="Documented variance reasons")
        notes = ui.table(["When (UTC)", "Author", "Note"], [[ui.when(n["created_at"]), n["author"], n["note"]]
                                                           for n in v["notes"]], caption="Case notes")
        asof = ui.get_form(f"/cases/{case_id}", ui.text_input("as_of", "Length of stay as of (open cases)",
                                                              as_of or "", "date", maxlength=10), "Recalculate")
        parts = [summary, ui.render("<h2>Expected versus actual</h2><div class=\"toolbar\">{f}</div>{t}", f=asof,
                                    t=variance), actual, reasons, notes]
        if request.user.has("write"):
            parts.append(self._case_actions(request, case_id, c))
        return f"Case {c['case_code']}", ui.join(parts)

    @staticmethod
    def _variance_table(v: dict[str, Any]) -> ui.Markup:
        los = v["los"]
        rows = [["Length of stay (days)", los["expected"], los["actual"], _signed(los["variance"]),
                 "discharge date" if los["basis"] == "discharge" else "as-of date"]]
        for key in ("charges", "fixed_cost", "variable_cost", "reimbursement"):
            m = v[key]
            rows.append([METRIC_LABELS[key], _money(m["expected"]), _money(m["actual"]), _signed(m["variance"]),
                         "recorded resources" if m["actual"] is not None else "not tracked"])
        return ui.table(["Metric", "Expected", "Actual", "Variance", "Basis"], rows,
                        caption="Variance (positive = over plan)")

    def _case_actions(self, request: ui.Request, case_id: int, c: dict[str, Any]) -> ui.Markup:
        resource = ui.post_form(request, f"/cases/{case_id}/resources", ui.join([
            ui.render("<div class=\"grid2\"><div>{a}</div><div>{b}</div><div>{c}</div><div>{d}</div><div>{e}</div>"
                      "<div>{f}</div><div>{g}</div><div>{h}</div></div>",
                      a=ui.text_input("item", "Resource", required=True, maxlength=200),
                      b=ui.text_input("department", "Department", maxlength=80),
                      c=ui.text_input("category", "Category", maxlength=80),
                      d=ui.text_input("day", "Day of stay", "0", "number", maxlength=4),
                      e=ui.text_input("service_date", "Service date", kind="date", maxlength=10),
                      f=ui.text_input("quantity", "Quantity", "1", maxlength=16),
                      g=ui.text_input("unit_cost", "Unit cost ($)", "0", maxlength=16),
                      h=ui.select("cost_type", "Cost type", COST_TYPES))]), "Record resource")
        reason = ui.post_form(request, f"/cases/{case_id}/variance-reasons", ui.join([
            ui.select("metric", "Metric", [(m, METRIC_LABELS[m]) for m in sorted(VARIANCE_METRICS)]),
            ui.textarea("reason", "Reason for the variance", required=True, maxlength=2000)]), "Add reason")
        note = ui.post_form(request, f"/cases/{case_id}/notes",
                            ui.textarea("note", "Note", required=True, maxlength=8000), "Add note", "secondary")
        out = [ui.render("<h2>Update this case</h2><div class=\"grid2\"><fieldset><legend>Record an actual resource"
                         "</legend>{r}</fieldset><fieldset><legend>Explain a variance</legend>{v}</fieldset></div>"
                         "<fieldset><legend>Case note</legend>{n}</fieldset>", r=resource, v=reason, n=note)]
        if c["status"] == "open":
            out.append(ui.render("<fieldset><legend>Discharge</legend>{f}</fieldset>", f=ui.post_form(
                request, f"/cases/{case_id}/discharge",
                ui.text_input("discharge_date", "Discharge date", kind="date", required=True, maxlength=10),
                "Discharge case", "danger", confirm_reason=True,
                reason_label="Discharge note (required; saved as a case note)")))
        return ui.join(out)

    def add_resource(self, request: ui.Request) -> ui.Response:
        case_id = self._id(request, "case_id")
        f = request.form
        body = {k: f.get(k, "") for k in ("item", "department", "category", "service_date", "cost_type")}
        body.update(day=f.get("day") or 0, quantity=f.get("quantity") or 1, unit_cost=f.get("unit_cost") or 0)
        if not body["service_date"]:
            body.pop("service_date")
        self.call(request.user, "POST", f"/cases/{case_id}/actual-items", body=body)
        request.flash("Resource recorded.")
        return ui.redirect(f"/cases/{case_id}")

    def add_reason(self, request: ui.Request) -> ui.Response:
        case_id = self._id(request, "case_id")
        self.call(request.user, "POST", f"/cases/{case_id}/variance-reasons",
                  body={"metric": request.form.get("metric"), "reason": request.form.get("reason")})
        request.flash("Variance reason recorded.")
        return ui.redirect(f"/cases/{case_id}")

    def add_note(self, request: ui.Request) -> ui.Response:
        case_id = self._id(request, "case_id")
        self.call(request.user, "POST", f"/cases/{case_id}/notes", body={"note": request.form.get("note")})
        request.flash("Note added.")
        return ui.redirect(f"/cases/{case_id}")

    def discharge(self, request: ui.Request) -> ui.Response:
        case_id = self._id(request, "case_id")
        note = ui.require_confirmation(request.form)
        self.call(request.user, "POST", f"/cases/{case_id}/discharge",
                  body={"discharge_date": request.form.get("discharge_date")})
        self.call(request.user, "POST", f"/cases/{case_id}/notes", body={"note": f"Discharge: {note}"})
        request.flash("Case discharged.")
        return ui.redirect(f"/cases/{case_id}")

    # -- reports --------------------------------------------------------------------------------------------
    def variance_report(self, request: ui.Request) -> tuple[str, ui.Markup]:
        status = request.query.get("status", "")
        manager = request.query.get("case_manager", "")[:64]
        if status and status not in CASE_STATUSES:
            raise ui.UIError(400, "Unknown case status.")
        user = request.user
        cases = self.call(user, "GET", "/cases", {"status": status, "case_manager": manager,
                                                  "limit": str(REPORT_LIMIT)})
        rows = []
        for c in cases:
            v = self.call(user, "GET", f"/cases/{c['case_id']}/variance")["variance"]
            rows.append([ui.link(f"/cases/{c['case_id']}", c["case_code"]), c["status"], c["case_manager"],
                         f"{v['los']['expected']} / {v['los']['actual']}", _signed(v["los"]["variance"]),
                         _signed(v["charges"]["variance"]), _signed(v["fixed_cost"]["variance"]),
                         _signed(v["variable_cost"]["variance"]), len(v["variance_reasons"])])
        filt = ui.get_form("/reports/variance", ui.join([
            ui.select("status", "Status", [("", "Any"), *((s, s.title()) for s in sorted(CASE_STATUSES))], status),
            ui.text_input("case_manager", "Case manager", manager, maxlength=64)]), "Run report")
        return "Expected versus actual variance", ui.render(
            "<div class=\"toolbar\">{f}</div>{t}<p class=\"muted\">Up to {n} most recent cases. Positive variance "
            "(red) is over plan; open-case length of stay is counted to today.</p>", f=filt, n=REPORT_LIMIT,
            t=ui.table(["Case", "Status", "Case manager", "LOS exp / act", "LOS var", "Charges var", "Fixed var",
                        "Variable var", "Reasons"], rows, caption=f"Variance by case ({len(rows)})"))

    def audit(self, request: ui.Request) -> tuple[str, ui.Markup]:
        events = self.call(request.user, "GET", "/audit", {"limit": "200"})
        return "Audit trail", ui.table(["When (UTC)", "Actor", "Action", "Entity", "Details"],
                                       self.audit_rows(events), caption="Most recent 200 events")


def create_ui(service: RCM) -> ui.UIApp:
    web = WebUI(service)
    case = r"(?P<case_id>[0-9]{1,12})"
    return ui.UIApp(
        title="Casendex",
        authenticate=web.authenticate,
        revalidate=web.revalidate,
        pages=(
            ui.page("GET", r"/", "read", web.home, "home"),
            ui.page("GET", r"/pathways", "read", web.pathways, "pathways"),
            ui.page("GET", r"/pathways/new", "write", web.pathway_form, "pathways.new"),
            ui.page("POST", r"/pathways/new", "write", web.pathway_create, "pathways.create"),
            ui.page("GET", r"/pathways/(?P<pathway_id>[0-9]{1,12})", "read", web.pathway, "pathways.view"),
            ui.page("GET", r"/cases", "read", web.cases, "cases"),
            ui.page("GET", r"/cases/new", "write", web.case_form, "cases.new"),
            ui.page("POST", r"/cases/new", "write", web.case_create, "cases.create"),
            ui.page("GET", rf"/cases/{case}", "read", web.case, "cases.view"),
            ui.page("POST", rf"/cases/{case}/resources", "write", web.add_resource, "cases.resource"),
            ui.page("POST", rf"/cases/{case}/variance-reasons", "write", web.add_reason, "cases.reason"),
            ui.page("POST", rf"/cases/{case}/notes", "write", web.add_note, "cases.note"),
            ui.page("POST", rf"/cases/{case}/discharge", "write", web.discharge, "cases.discharge"),
            ui.page("GET", r"/reports/variance", "read", web.variance_report, "reports.variance"),
            ui.page("GET", r"/audit", "admin", web.audit, "audit"),
        ),
        nav=(("/", "Overview", "read"), ("/cases", "Cases", "read"), ("/pathways", "Pathways", "read"),
             ("/reports/variance", "Variance report", "read"), ("/audit", "Audit trail", "admin")),
        login_help="Sign in with the API access token your operator created with 'casendex create-token'.",
        error_map=((Forbidden, 403), (NotFound, 404), (BadRequest, 400), (sqlite3.IntegrityError, 409),
                   (ValueError, 400), (KeyError, 400)),
    )

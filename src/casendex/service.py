"""Resource Case Management service on SQLite.

Hardened successor of casendex (ZIP E), a Python starter modelled on the Casendex
Resource Case Management concepts. Changes per the 2026-11-13 evaluation: money is integer cents
and quantities integer thousandths (E-11), length of stay uses one formula for open and
discharged cases (E-11), variance reasons are audited, lists are bounded, and the shared core
fixes connection leaks, unbounded bodies, the spoofable actor and unaudited reads (E-8).
"""
from __future__ import annotations

import sqlite3
from datetime import date
from typing import Any

from .core import BadRequest, NotFound, SQLiteStore, parse_int, parse_text, utc_now
from .money import fmt, fmt_qty, line_cents, to_cents, to_milli

COST_TYPES = {"fixed": "actual_fixed_cents", "variable": "actual_variable_cents", "charge": "actual_charges_cents"}
CASE_STATUSES = frozenset({"open", "discharged", "closed"})
VARIANCE_METRICS = frozenset({"los", "charges", "fixed_cost", "variable_cost", "reimbursement", "resource"})
ESTIMATES = ("charges", "fixed_cost", "variable_cost", "reimbursement")

SCHEMA = """
CREATE TABLE IF NOT EXISTS pathways(
    pathway_id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE,
    description TEXT NOT NULL DEFAULT '', expected_los INTEGER NOT NULL DEFAULT 0,
    expected_charges_cents INTEGER NOT NULL DEFAULT 0,
    expected_fixed_cost_cents INTEGER NOT NULL DEFAULT 0,
    expected_variable_cost_cents INTEGER NOT NULL DEFAULT 0,
    expected_reimbursement_cents INTEGER NOT NULL DEFAULT 0,
    active INTEGER NOT NULL DEFAULT 1, created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS pathway_items(
    item_id INTEGER PRIMARY KEY, pathway_id INTEGER NOT NULL REFERENCES pathways(pathway_id),
    day INTEGER NOT NULL, department TEXT NOT NULL DEFAULT '', category TEXT NOT NULL DEFAULT '',
    item TEXT NOT NULL, quantity_milli INTEGER NOT NULL DEFAULT 1000,
    unit_cost_cents INTEGER NOT NULL DEFAULT 0, cost_type TEXT NOT NULL DEFAULT 'variable'
);
CREATE TABLE IF NOT EXISTS cases(
    case_id INTEGER PRIMARY KEY, case_code TEXT NOT NULL UNIQUE,
    patient_code TEXT NOT NULL DEFAULT '', first_name TEXT NOT NULL DEFAULT '',
    last_name TEXT NOT NULL DEFAULT '', admission_date TEXT NOT NULL,
    discharge_date TEXT, drg INTEGER, payor_code TEXT NOT NULL DEFAULT '',
    case_manager TEXT NOT NULL DEFAULT '', pathway_id INTEGER REFERENCES pathways(pathway_id),
    estimated_los INTEGER NOT NULL DEFAULT 0,
    estimated_charges_cents INTEGER NOT NULL DEFAULT 0,
    estimated_fixed_cost_cents INTEGER NOT NULL DEFAULT 0,
    estimated_variable_cost_cents INTEGER NOT NULL DEFAULT 0,
    estimated_reimbursement_cents INTEGER NOT NULL DEFAULT 0,
    actual_charges_cents INTEGER NOT NULL DEFAULT 0,
    actual_fixed_cents INTEGER NOT NULL DEFAULT 0,
    actual_variable_cents INTEGER NOT NULL DEFAULT 0,
    chief_complaint TEXT NOT NULL DEFAULT '', location TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'open', created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_cases_admit ON cases(admission_date);
CREATE INDEX IF NOT EXISTS ix_cases_manager ON cases(case_manager, status);
CREATE TABLE IF NOT EXISTS actual_items(
    item_id INTEGER PRIMARY KEY, case_id INTEGER NOT NULL REFERENCES cases(case_id) ON DELETE CASCADE,
    service_date TEXT, day INTEGER NOT NULL DEFAULT 0, department TEXT NOT NULL DEFAULT '',
    category TEXT NOT NULL DEFAULT '', item TEXT NOT NULL, quantity_milli INTEGER NOT NULL DEFAULT 1000,
    unit_cost_cents INTEGER NOT NULL DEFAULT 0, amount_cents INTEGER NOT NULL DEFAULT 0,
    cost_type TEXT NOT NULL DEFAULT 'variable', recorded_by TEXT NOT NULL, created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS case_notes(
    note_id INTEGER PRIMARY KEY, case_id INTEGER NOT NULL REFERENCES cases(case_id) ON DELETE CASCADE,
    author TEXT NOT NULL, note TEXT NOT NULL, created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS variance_reasons(
    reason_id INTEGER PRIMARY KEY, case_id INTEGER NOT NULL REFERENCES cases(case_id) ON DELETE CASCADE,
    metric TEXT NOT NULL, reason TEXT NOT NULL, author TEXT NOT NULL, created_at TEXT NOT NULL
);
"""


def _date(value: Any, field: str) -> str:
    try:
        return date.fromisoformat(str(value)).isoformat()
    except ValueError as exc:
        raise BadRequest(f"{field} must be an ISO date (YYYY-MM-DD)") from exc


def length_of_stay(admission: str, discharge: str | None, as_of: date | None = None) -> int:
    """Midnight count: days between admission and discharge (or ``as_of`` for open cases).

    One formula for both open and discharged cases; same-day stays are 0 days. The prior port
    added +1 for open cases only, so a case's LOS jumped when it was discharged."""
    end = date.fromisoformat(discharge) if discharge else (as_of or date.today())
    return max(0, (end - date.fromisoformat(admission)).days)


def _money_view(row: dict[str, Any]) -> dict[str, Any]:
    out = {}
    for key, value in row.items():
        if key.endswith("_cents"):
            out[key[:-6]] = fmt(value)
        elif key == "quantity_milli":
            out["quantity"] = fmt_qty(value)
        else:
            out[key] = value
    return out


class RCM(SQLiteStore):
    schema = SCHEMA

    def _case(self, db: sqlite3.Connection, case_id: int) -> dict[str, Any]:
        row = db.execute("SELECT * FROM cases WHERE case_id=?", (case_id,)).fetchone()
        if row is None:
            raise NotFound(f"Unknown case {case_id}")
        return dict(row)

    @staticmethod
    def _item(item: Any) -> dict[str, Any]:
        if not isinstance(item, dict):
            raise BadRequest("resource item must be an object")
        cost_type = item.get("cost_type", "variable")
        if cost_type not in COST_TYPES:
            raise BadRequest("cost_type must be fixed, variable, or charge")
        return {"day": parse_int(item.get("day", 0), "day", 0, 3650),
                "department": parse_text(item.get("department"), "department", 80),
                "category": parse_text(item.get("category"), "category", 80),
                "item": parse_text(item.get("item"), "item", 200, required=True),
                "quantity_milli": to_milli(item.get("quantity", 1), "quantity"),
                "unit_cost_cents": to_cents(item.get("unit_cost", 0), "unit_cost"),
                "cost_type": cost_type}

    # -- pathways ----------------------------------------------------------------
    def create_pathway(self, data: dict[str, Any], actor: str) -> dict[str, Any]:
        name = parse_text(data.get("name"), "name", 120, required=True)
        los = parse_int(data.get("expected_los", 0), "expected_los", 0, 3650)
        money = [to_cents(data.get(f"expected_{k}", 0), f"expected_{k}") for k in ESTIMATES]
        items = data.get("items", [])
        if not isinstance(items, list) or len(items) > 500:
            raise BadRequest("items must be a list of at most 500 objects")
        clean_items = [self._item(i) for i in items]
        with self.connect() as db:
            cur = db.execute(
                "INSERT INTO pathways(name,description,expected_los,expected_charges_cents,expected_fixed_cost_cents,"
                "expected_variable_cost_cents,expected_reimbursement_cents,created_at) VALUES(?,?,?,?,?,?,?,?)",
                (name, parse_text(data.get("description"), "description", 2000), los, *money, utc_now()))
            pid = cur.lastrowid
            for item in clean_items:
                db.execute("INSERT INTO pathway_items(pathway_id,day,department,category,item,quantity_milli,"
                           "unit_cost_cents,cost_type) VALUES(?,?,?,?,?,?,?,?)",
                           (pid, item["day"], item["department"], item["category"], item["item"],
                            item["quantity_milli"], item["unit_cost_cents"], item["cost_type"]))
            self.audit(db, actor, "create_pathway", "pathway", pid, {"items": len(clean_items)})
        return self.get_pathway(pid, actor)

    def get_pathway(self, pathway_id: int, actor: str) -> dict[str, Any]:
        with self.connect() as db:
            row = db.execute("SELECT * FROM pathways WHERE pathway_id=?", (pathway_id,)).fetchone()
            if row is None:
                raise NotFound(f"Unknown pathway {pathway_id}")
            items = [_money_view(dict(r)) for r in db.execute(
                "SELECT * FROM pathway_items WHERE pathway_id=? ORDER BY day, item_id", (pathway_id,))]
            self.audit(db, actor, "read_pathway", "pathway", pathway_id)
            return {**_money_view(dict(row)), "items": items}

    def list_pathways(self, actor: str) -> list[dict[str, Any]]:
        with self.connect() as db:
            rows = [_money_view(dict(r)) for r in db.execute("SELECT * FROM pathways WHERE active=1 ORDER BY name")]
            self.audit(db, actor, "list_pathways", "pathway", None, {"results": len(rows)})
            return rows

    # -- cases -------------------------------------------------------------------
    def create_case(self, data: dict[str, Any], actor: str) -> dict[str, Any]:
        code = parse_text(data.get("case_code"), "case_code", 64, required=True)
        if "admission_date" not in data:
            raise BadRequest("admission_date is required")
        admit = _date(data["admission_date"], "admission_date")
        discharge = _date(data["discharge_date"], "discharge_date") if data.get("discharge_date") else None
        if discharge and discharge < admit:
            raise BadRequest("discharge_date cannot precede admission_date")
        status = parse_text(data.get("status") or ("discharged" if discharge else "open"), "status", 20)
        if status not in CASE_STATUSES:
            raise BadRequest("status must be open, discharged or closed")
        drg = parse_int(data["drg"], "drg", 0, 9999) if data.get("drg") not in (None, "") else None
        pathway_id = parse_int(data["pathway_id"], "pathway_id", 1) if data.get("pathway_id") else None
        est = {k: to_cents(data.get(f"estimated_{k}", 0), f"estimated_{k}") for k in ESTIMATES}
        est_los = parse_int(data.get("estimated_los", 0), "estimated_los", 0, 3650)
        now = utc_now()
        with self.connect() as db:
            if pathway_id:
                pathway = db.execute("SELECT * FROM pathways WHERE pathway_id=? AND active=1", (pathway_id,)).fetchone()
                if pathway is None:
                    raise BadRequest("pathway_id does not identify an active pathway")
                # Pathway estimates initialise case estimates unless explicitly supplied.
                if "estimated_los" not in data:
                    est_los = pathway["expected_los"]
                for k in ESTIMATES:
                    if f"estimated_{k}" not in data:
                        est[k] = pathway[f"expected_{k}_cents"]
            cur = db.execute(
                "INSERT INTO cases(case_code,patient_code,first_name,last_name,admission_date,discharge_date,drg,"
                "payor_code,case_manager,pathway_id,estimated_los,estimated_charges_cents,estimated_fixed_cost_cents,"
                "estimated_variable_cost_cents,estimated_reimbursement_cents,chief_complaint,location,status,"
                "created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                (code, parse_text(data.get("patient_code"), "patient_code", 64),
                 parse_text(data.get("first_name"), "first_name", 80),
                 parse_text(data.get("last_name"), "last_name", 80),
                 admit, discharge, drg, parse_text(data.get("payor_code"), "payor_code", 32),
                 parse_text(data.get("case_manager"), "case_manager", 64), pathway_id, est_los,
                 est["charges"], est["fixed_cost"], est["variable_cost"], est["reimbursement"],
                 parse_text(data.get("chief_complaint"), "chief_complaint", 500),
                 parse_text(data.get("location"), "location", 80), status, now, now))
            self.audit(db, actor, "create_case", "case", cur.lastrowid, {"pathway_id": pathway_id})
            return _money_view(self._case(db, cur.lastrowid))

    def get_case(self, case_id: int, actor: str) -> dict[str, Any]:
        with self.connect() as db:
            case = self._case(db, case_id)
            self.audit(db, actor, "read_case", "case", case_id)
            return _money_view(case)

    def discharge(self, case_id: int, discharge_date: Any, actor: str) -> dict[str, Any]:
        day = _date(discharge_date, "discharge_date")
        with self.connect() as db:
            case = self._case(db, case_id)
            if day < case["admission_date"]:
                raise BadRequest("discharge_date cannot precede admission_date")
            db.execute("UPDATE cases SET discharge_date=?, status='discharged', updated_at=? WHERE case_id=?",
                       (day, utc_now(), case_id))
            self.audit(db, actor, "discharge_case", "case", case_id)
            return _money_view(self._case(db, case_id))

    def list_cases(self, actor: str, status: str | None = None, case_manager: str | None = None,
                   limit: Any = 200) -> list[dict[str, Any]]:
        limit = parse_int(limit, "limit", 1, 1000)
        if status and status not in CASE_STATUSES:
            raise BadRequest("status must be open, discharged or closed")
        with self.connect() as db:
            rows = db.execute(
                "SELECT * FROM cases WHERE (?='' OR status=?) AND (?='' OR case_manager=?) "
                "ORDER BY admission_date DESC, case_id DESC LIMIT ?",
                (status or "", status or "", case_manager or "", case_manager or "", limit)).fetchall()
            self.audit(db, actor, "list_cases", "case", None, {"results": len(rows)})
            return [_money_view(dict(r)) for r in rows]

    def add_actual(self, case_id: int, item: dict[str, Any], actor: str) -> dict[str, Any]:
        clean = self._item(item)
        service_date = _date(item["service_date"], "service_date") if item.get("service_date") else None
        amount = line_cents(clean["quantity_milli"], clean["unit_cost_cents"])
        column = COST_TYPES[clean["cost_type"]]
        with self.connect() as db:
            self._case(db, case_id)
            cur = db.execute(
                "INSERT INTO actual_items(case_id,service_date,day,department,category,item,quantity_milli,"
                "unit_cost_cents,amount_cents,cost_type,recorded_by,created_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",
                (case_id, service_date, clean["day"], clean["department"], clean["category"], clean["item"],
                 clean["quantity_milli"], clean["unit_cost_cents"], amount, clean["cost_type"], actor, utc_now()))
            # Column name comes from the fixed COST_TYPES mapping, never from input.
            if column == "actual_fixed_cents":
                db.execute("UPDATE cases SET actual_fixed_cents=actual_fixed_cents+?, updated_at=? WHERE case_id=?",
                           (amount, utc_now(), case_id))
            elif column == "actual_variable_cents":
                db.execute("UPDATE cases SET actual_variable_cents=actual_variable_cents+?, updated_at=? "
                           "WHERE case_id=?", (amount, utc_now(), case_id))
            else:
                db.execute("UPDATE cases SET actual_charges_cents=actual_charges_cents+?, updated_at=? "
                           "WHERE case_id=?", (amount, utc_now(), case_id))
            self.audit(db, actor, "add_actual_item", "case", case_id,
                       {"item_id": cur.lastrowid, "amount_cents": amount})
            return _money_view(dict(db.execute("SELECT * FROM actual_items WHERE item_id=?",
                                               (cur.lastrowid,)).fetchone()))

    def add_note(self, case_id: int, note: Any, actor: str) -> dict[str, Any]:
        note = parse_text(note, "note", 8000, required=True)
        with self.connect() as db:
            self._case(db, case_id)
            cur = db.execute("INSERT INTO case_notes(case_id,author,note,created_at) VALUES(?,?,?,?)",
                             (case_id, actor, note, utc_now()))
            self.audit(db, actor, "add_note", "case", case_id, {"note_id": cur.lastrowid})
            return dict(db.execute("SELECT * FROM case_notes WHERE note_id=?", (cur.lastrowid,)).fetchone())

    def add_variance_reason(self, case_id: int, metric: Any, reason: Any, actor: str) -> dict[str, Any]:
        if metric not in VARIANCE_METRICS:
            raise BadRequest("unsupported variance metric")
        reason = parse_text(reason, "reason", 2000, required=True)
        with self.connect() as db:
            self._case(db, case_id)
            cur = db.execute("INSERT INTO variance_reasons(case_id,metric,reason,author,created_at) VALUES(?,?,?,?,?)",
                             (case_id, metric, reason, actor, utc_now()))
            self.audit(db, actor, "add_variance_reason", "case", case_id, {"reason_id": cur.lastrowid,
                                                                           "metric": metric})
            return dict(db.execute("SELECT * FROM variance_reasons WHERE reason_id=?", (cur.lastrowid,)).fetchone())

    def variance(self, case_id: int, actor: str, as_of: str | None = None) -> dict[str, Any]:
        as_of_date = date.fromisoformat(_date(as_of, "as_of")) if as_of else None
        with self.connect() as db:
            case = self._case(db, case_id)
            los = length_of_stay(case["admission_date"], case["discharge_date"], as_of_date)
            cents = {"charges": (case["estimated_charges_cents"], case["actual_charges_cents"]),
                     "fixed_cost": (case["estimated_fixed_cost_cents"], case["actual_fixed_cents"]),
                     "variable_cost": (case["estimated_variable_cost_cents"], case["actual_variable_cents"]),
                     "reimbursement": (case["estimated_reimbursement_cents"], None)}
            result: dict[str, Any] = {"los": {"expected": case["estimated_los"], "actual": los,
                                              "variance": los - case["estimated_los"],
                                              "basis": "discharge" if case["discharge_date"] else "as_of"}}
            for name, (expected, actual) in cents.items():
                result[name] = {"expected": fmt(expected), "actual": fmt(actual),
                                "variance": None if actual is None else fmt(actual - expected)}
            result["actual_items"] = [_money_view(dict(r)) for r in db.execute(
                "SELECT * FROM actual_items WHERE case_id=? ORDER BY day, item_id", (case_id,))]
            result["notes"] = [dict(r) for r in db.execute(
                "SELECT * FROM case_notes WHERE case_id=? ORDER BY note_id", (case_id,))]
            result["variance_reasons"] = [dict(r) for r in db.execute(
                "SELECT * FROM variance_reasons WHERE case_id=? ORDER BY reason_id", (case_id,))]
            self.audit(db, actor, "read_variance", "case", case_id)
            return {"case": _money_view(case), "variance": result}

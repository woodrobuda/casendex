# Copyright 2026 Roy Woods
"""casendex adapter for the read-only AI layer.

Case tools return case codes and money/LOS figures but not patient names, patient codes, chief
complaints or free-text notes (only counts); variance-reason text is returned because it explains a
variance, and is pattern-redacted. Pathway (care-plan template) tools contain no patient data.
Creating cases, discharging, recording actual items, notes and variance reasons stay with humans.
"""

from __future__ import annotations

import os
from collections.abc import Mapping
from datetime import date
from typing import Any

from ..money import fmt, fmt_qty
from ..service import CASE_STATUSES, length_of_stay
from .killswitch import require_enabled
from .runtime import AdapterSpec, Runtime, build_runtime
from .sqlite_source import ReadOnlySQLite, app_token_resolver
from .tools import Tool, ToolError

ID_SCHEMA = {"type": "integer", "minimum": 1, "maximum": 2_147_483_647}
LIMIT = {"type": "integer", "minimum": 1, "maximum": 100, "default": 25}
SYSTEM_PROMPT = """\
Application: casendex, resource case management analytics: care pathways (expected length of stay and \
costs), cases, planned vs actual resource use, and expected-vs-actual variance. Money is in dollars as decimal \
strings; LOS is a midnight count. Explain variances and patterns; do not make clinical judgements. You cannot \
create or discharge cases or record items, notes or variance reasons; use propose_change for a case manager.
"""
HOW_TO_APPLY = (
    "A case manager with the 'write' API role records it through the casendex API (e.g. POST "
    "/cases/{id}/variance-reasons, /cases/{id}/notes, /cases/{id}/discharge). Nothing was changed by the AI."
)


def _parse_day(value: str) -> date | None:
    if not value:
        return None
    try:
        return date.fromisoformat(value)
    except ValueError as exc:
        raise ToolError("as_of must be YYYY-MM-DD") from exc


def _case_view(row: Mapping[str, Any], as_of: date | None) -> dict[str, Any]:
    los = length_of_stay(row["admission_date"], row["discharge_date"], as_of)
    return {
        "case_id": row["case_id"],
        "case_code": row["case_code"],
        "status": row["status"],
        "drg": row["drg"],
        "payor_code": row["payor_code"],
        "case_manager": row["case_manager"],
        "pathway_id": row["pathway_id"],
        "admission_date": row["admission_date"],
        "discharge_date": row["discharge_date"],
        "los": {"expected": row["estimated_los"], "actual": los, "variance": los - row["estimated_los"]},
        "charges": _money(row["estimated_charges_cents"], row["actual_charges_cents"]),
        "fixed_cost": _money(row["estimated_fixed_cost_cents"], row["actual_fixed_cents"]),
        "variable_cost": _money(row["estimated_variable_cost_cents"], row["actual_variable_cents"]),
        "expected_reimbursement": fmt(row["estimated_reimbursement_cents"]),
    }


def _money(expected: int, actual: int) -> dict[str, Any]:
    return {"expected": fmt(expected), "actual": fmt(actual), "variance": fmt(actual - expected)}


def _amounts(row: Mapping[str, Any]) -> dict[str, Any]:
    out = {k: v for k, v in row.items() if k != "cents"}
    out["amount"] = fmt(int(row.get("cents") or 0))
    return out


# Queries read whole rows; _case_view() whitelists the fields that leave the adapter.
class RcmTools:
    def __init__(self, source: ReadOnlySQLite) -> None:
        self.db = source

    def portfolio_summary(self, _args: dict[str, Any]) -> dict[str, Any]:
        totals = self.db.one(
            "SELECT COUNT(*) AS cases, COALESCE(SUM(estimated_charges_cents),0) AS est_charges, "
            "COALESCE(SUM(actual_charges_cents),0) AS act_charges, "
            "COALESCE(SUM(estimated_fixed_cost_cents + estimated_variable_cost_cents),0) AS est_cost, "
            "COALESCE(SUM(actual_fixed_cents + actual_variable_cents),0) AS act_cost FROM cases"
        )
        return {
            "cases_by_status": {
                r["status"]: r["n"] for r in self.db.rows("SELECT status, COUNT(*) AS n FROM cases GROUP BY status")
            },
            "active_pathways": self.db.scalar("SELECT COUNT(*) FROM pathways WHERE active=1"),
            "charges": _money(totals["est_charges"], totals["act_charges"]),
            "cost": _money(totals["est_cost"], totals["act_cost"]),
            "cases": totals["cases"],
        }

    def list_pathways(self, _args: dict[str, Any]) -> list[dict[str, Any]]:
        rows = self.db.rows(
            "SELECT p.*, (SELECT COUNT(*) FROM pathway_items i WHERE i.pathway_id=p.pathway_id) AS items, "
            "(SELECT COUNT(*) FROM cases c WHERE c.pathway_id=p.pathway_id) AS cases FROM pathways p "
            "WHERE active=1 ORDER BY name LIMIT 200"
        )
        return [
            {
                "pathway_id": r["pathway_id"],
                "name": r["name"],
                "expected_los": r["expected_los"],
                "expected_charges": fmt(r["expected_charges_cents"]),
                "expected_cost": fmt(r["expected_fixed_cost_cents"] + r["expected_variable_cost_cents"]),
                "expected_reimbursement": fmt(r["expected_reimbursement_cents"]),
                "items": r["items"],
                "cases": r["cases"],
            }
            for r in rows
        ]

    def get_pathway(self, args: dict[str, Any]) -> dict[str, Any]:
        row = self.db.one("SELECT * FROM pathways WHERE pathway_id=?", (args["pathway_id"],), missing="unknown pathway")
        items = self.db.rows(
            "SELECT day, department, category, item, quantity_milli, unit_cost_cents, cost_type FROM pathway_items "
            "WHERE pathway_id=? ORDER BY day, item_id LIMIT 500",
            (row["pathway_id"],),
        )
        return {
            "pathway_id": row["pathway_id"],
            "name": row["name"],
            "description": row["description"],
            "expected_los": row["expected_los"],
            "active": bool(row["active"]),
            "items": [
                {
                    **{k: i[k] for k in ("day", "department", "category", "item", "cost_type")},
                    "quantity": fmt_qty(i["quantity_milli"]),
                    "unit_cost": fmt(i["unit_cost_cents"]),
                }
                for i in items
            ],
        }

    def list_cases(self, args: dict[str, Any]) -> list[dict[str, Any]]:
        as_of = _parse_day(args["as_of"])
        rows = self.db.rows(
            "SELECT * FROM cases WHERE (?='' OR status=?) AND (? IS NULL OR pathway_id=?) "
            "ORDER BY admission_date DESC, case_id DESC LIMIT ?",
            (args["status"], args["status"], args.get("pathway_id"), args.get("pathway_id"), args["limit"]),
        )
        return [_case_view(r, as_of) for r in rows]

    def case_variance(self, args: dict[str, Any]) -> dict[str, Any]:
        as_of = _parse_day(args["as_of"])
        row = self.db.one(
            "SELECT * FROM cases WHERE case_id=?",
            (args["case_id"],),
            missing="unknown case",
        )
        by_department = self.db.rows(
            "SELECT department, cost_type, COUNT(*) AS items, SUM(amount_cents) AS cents FROM actual_items "
            "WHERE case_id=? GROUP BY department, cost_type ORDER BY cents DESC",
            (row["case_id"],),
        )
        planned = self.db.rows(
            "SELECT department, cost_type, COUNT(*) AS items, SUM(unit_cost_cents * quantity_milli / 1000) AS cents "
            "FROM pathway_items WHERE pathway_id=? GROUP BY department, cost_type",
            (row["pathway_id"],),
        )
        reasons = self.db.rows(
            "SELECT metric, reason, created_at FROM variance_reasons WHERE case_id=? ORDER BY reason_id",
            (row["case_id"],),
        )
        return {
            **_case_view(row, as_of),
            "los_basis": "discharge" if row["discharge_date"] else "as_of",
            "actual_by_department": [_amounts(r) for r in by_department],
            "planned_by_department": [_amounts(r) for r in planned],
            "variance_reasons": reasons,
            "notes_count": self.db.scalar("SELECT COUNT(*) FROM case_notes WHERE case_id=?", (row["case_id"],)),
        }

    def variance_by_pathway(self, args: dict[str, Any]) -> list[dict[str, Any]]:
        rows = self.db.rows(
            "SELECT p.pathway_id, p.name, COUNT(c.case_id) AS cases, "
            "AVG(c.estimated_los) AS avg_expected_los, "
            "SUM(c.actual_charges_cents - c.estimated_charges_cents) AS charges_variance, "
            "SUM(c.actual_fixed_cents + c.actual_variable_cents - c.estimated_fixed_cost_cents "
            "- c.estimated_variable_cost_cents) AS cost_variance "
            "FROM pathways p LEFT JOIN cases c ON c.pathway_id=p.pathway_id AND (?='' OR c.status=?) "
            "GROUP BY p.pathway_id ORDER BY p.name LIMIT 200",
            (args["status"], args["status"]),
        )
        out = []
        for r in rows:
            cases = self.db.rows(
                "SELECT admission_date, discharge_date FROM cases WHERE pathway_id=? AND discharge_date IS NOT NULL",
                (r["pathway_id"],),
            )
            stays = [length_of_stay(c["admission_date"], c["discharge_date"]) for c in cases]
            out.append(
                {
                    "pathway_id": r["pathway_id"],
                    "name": r["name"],
                    "cases": r["cases"],
                    "avg_expected_los": round(r["avg_expected_los"], 2) if r["avg_expected_los"] is not None else None,
                    "avg_actual_los_discharged": round(sum(stays) / len(stays), 2) if stays else None,
                    "charges_variance_total": fmt(r["charges_variance"] or 0),
                    "cost_variance_total": fmt(r["cost_variance"] or 0),
                }
            )
        return out

    def tools(self) -> list[Tool]:
        obj = "object"
        status = {"type": "string", "enum": ["", *sorted(CASE_STATUSES)], "default": ""}
        as_of = {"type": "string", "maxLength": 10, "default": ""}
        return [
            Tool(
                "portfolio_summary",
                "Case counts by status, active pathways, total expected vs actual charges and cost.",
                self.portfolio_summary,
            ),
            Tool("list_pathways", "Active care pathways with expected LOS/costs and case counts.", self.list_pathways),
            Tool(
                "get_pathway",
                "One pathway's planned resource items by day.",
                self.get_pathway,
                {
                    "type": obj,
                    "properties": {"pathway_id": ID_SCHEMA},
                    "required": ["pathway_id"],
                    "additionalProperties": False,
                },
            ),
            Tool(
                "variance_by_pathway",
                "Per-pathway variance totals and average LOS (aggregate).",
                self.variance_by_pathway,
                {"type": obj, "properties": {"status": status}, "additionalProperties": False},
            ),
            Tool(
                "list_cases",
                "Cases (codes, dates, LOS and money variance; no patient names).",
                self.list_cases,
                {
                    "type": obj,
                    "properties": {"status": status, "pathway_id": ID_SCHEMA, "as_of": as_of, "limit": LIMIT},
                    "additionalProperties": False,
                },
                min_role="analyst",
            ),
            Tool(
                "case_variance",
                "Explain one case's expected-vs-actual variance: LOS, money, actual vs planned "
                "resources by department, recorded variance reasons.",
                self.case_variance,
                {
                    "type": obj,
                    "properties": {"case_id": ID_SCHEMA, "as_of": as_of},
                    "required": ["case_id"],
                    "additionalProperties": False,
                },
                min_role="analyst",
            ),
        ]


def build(env: Mapping[str, str] | None = None) -> Runtime:
    source_env = dict(os.environ if env is None else env)
    require_enabled(source_env)  # kill switch: nothing (database, auth, model) is touched while AI is off
    source = ReadOnlySQLite(source_env.get("CASENDEX_DATABASE", "casendex.sqlite3"))
    spec = AdapterSpec(
        app_name="casendex",
        tools=RcmTools(source).tools(),
        system_prompt=SYSTEM_PROMPT,
        how_to_apply=HOW_TO_APPLY,
        extra_sensitive_keys=("patient_code", "first_name", "last_name", "chief_complaint", "note"),
        principal_resolver=app_token_resolver(source),
    )
    return build_runtime(spec, source_env)

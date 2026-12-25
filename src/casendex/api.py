"""JSON API routes for Casendex."""
from __future__ import annotations

from typing import Any

from .core import JSONHandler, Principal, parse_int, route
from .service import RCM

Q = dict[str, str]
B = dict[str, Any]


def _id(params: Q, key: str) -> int:
    return parse_int(params[key], key, 1)


def list_pathways(s: RCM, p: Principal, params: Q, q: Q, b: B):
    return 200, s.list_pathways(p.actor)


def get_pathway(s: RCM, p: Principal, params: Q, q: Q, b: B):
    return 200, s.get_pathway(_id(params, "pathway_id"), p.actor)


def create_pathway(s: RCM, p: Principal, params: Q, q: Q, b: B):
    return 201, s.create_pathway(b, p.actor)


def list_cases(s: RCM, p: Principal, params: Q, q: Q, b: B):
    return 200, s.list_cases(p.actor, q.get("status") or None, q.get("case_manager") or None, q.get("limit", "200"))


def create_case(s: RCM, p: Principal, params: Q, q: Q, b: B):
    return 201, s.create_case(b, p.actor)


def get_case(s: RCM, p: Principal, params: Q, q: Q, b: B):
    return 200, s.get_case(_id(params, "case_id"), p.actor)


def discharge(s: RCM, p: Principal, params: Q, q: Q, b: B):
    return 200, s.discharge(_id(params, "case_id"), b.get("discharge_date"), p.actor)


def add_actual(s: RCM, p: Principal, params: Q, q: Q, b: B):
    return 201, s.add_actual(_id(params, "case_id"), b, p.actor)


def add_note(s: RCM, p: Principal, params: Q, q: Q, b: B):
    return 201, s.add_note(_id(params, "case_id"), b.get("note"), p.actor)


def add_reason(s: RCM, p: Principal, params: Q, q: Q, b: B):
    return 201, s.add_variance_reason(_id(params, "case_id"), b.get("metric"), b.get("reason"), p.actor)


def variance(s: RCM, p: Principal, params: Q, q: Q, b: B):
    return 200, s.variance(_id(params, "case_id"), p.actor, q.get("as_of") or None)


def audit(s: RCM, p: Principal, params: Q, q: Q, b: B):
    return 200, s.audit_events(q.get("entity_type") or None, q.get("entity_id") or None, q.get("limit", "100"))


CASE = r"(?P<case_id>[0-9]{1,12})"


class Handler(JSONHandler):
    routes = (
        route("GET", r"/pathways", "read", list_pathways),
        route("POST", r"/pathways", "write", create_pathway),
        route("GET", r"/pathways/(?P<pathway_id>[0-9]{1,12})", "read", get_pathway),
        route("GET", r"/cases", "read", list_cases),
        route("POST", r"/cases", "write", create_case),
        route("GET", rf"/cases/{CASE}", "read", get_case),
        route("POST", rf"/cases/{CASE}/discharge", "write", discharge),
        route("POST", rf"/cases/{CASE}/actual-items", "write", add_actual),
        route("POST", rf"/cases/{CASE}/notes", "write", add_note),
        route("POST", rf"/cases/{CASE}/variance-reasons", "write", add_reason),
        route("GET", rf"/cases/{CASE}/variance", "read", variance),
        route("GET", r"/audit", "admin", audit),
    )

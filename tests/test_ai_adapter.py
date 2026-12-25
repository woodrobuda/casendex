# Copyright 2026 Roy Woods
"""casendex AI adapter: read-only enforcement, variance explanation, masking. Synthetic data only."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
from typing import Any

import pytest
from starlette.testclient import TestClient

from casendex.ai.__main__ import main as ai_main
from casendex.ai.adapter import build
from casendex.ai.killswitch import EXIT_DISABLED, AIDisabledError
from casendex.ai.tools import Principal, ToolError
from casendex.ai.web import create_app
from casendex.service import RCM

ANALYST = Principal("analyst-1", "analyst", "test")
VIEWER = Principal("viewer-1", "viewer", "test")


@pytest.fixture(autouse=True)
def _ai_enabled(monkeypatch: pytest.MonkeyPatch) -> None:
    """These tests exercise the enabled layer; the disabled default is tested below and in test_ai_kill_switch.py."""
    monkeypatch.setenv("REPO_AI_ENABLED", "1")
    monkeypatch.delenv("REPO_AI_DISABLED", raising=False)


@pytest.fixture
def seeded(tmp_path: Path) -> dict[str, Any]:
    path = tmp_path / "rcm.sqlite3"
    rcm = RCM(path)
    pathway = rcm.create_pathway(
        {
            "name": "Hip replacement",
            "expected_los": 3,
            "expected_charges": "9000.00",
            "expected_fixed_cost": "2000",
            "expected_variable_cost": "3000",
            "items": [
                {"day": 1, "department": "Surgery", "item": "Implant", "unit_cost": "1500.00", "cost_type": "variable"}
            ],
        },
        "seed",
    )
    case = rcm.create_case(
        {
            "case_code": "C-77",
            "patient_code": "PT-9911",
            "first_name": "Avery",
            "last_name": "Example",
            "admission_date": "2026-01-01",
            "discharge_date": "2026-01-06",
            "pathway_id": pathway["pathway_id"],
            "estimated_los": 3,
            "estimated_charges": "9000",
            "chief_complaint": "left hip pain",
            "payor_code": "P1",
        },
        "seed",
    )
    rcm.add_actual(
        case["case_id"],
        {"department": "Surgery", "item": "Implant", "unit_cost": "1800.00", "cost_type": "variable"},
        "seed",
    )
    rcm.add_note(case["case_id"], "Patient Avery prefers morning calls", "seed")
    rcm.add_variance_reason(case["case_id"], "los", "Awaiting rehab bed", "seed")
    env = {
        "REPO_AI_ENABLED": "1",
        "CASENDEX_DATABASE": str(path),
        "REPO_AI_AUDIT_LOG": str(tmp_path / "ai-audit.jsonl"),
    }
    return {
        "path": path,
        "case": case["case_id"],
        "pathway": pathway["pathway_id"],
        "env": env,
        "token": rcm.create_token("cm1", "write"),
    }


def test_variance_tools_are_read_only_and_masked(seeded: dict[str, Any]) -> None:
    before = hashlib.sha256(seeded["path"].read_bytes()).hexdigest()
    reg = build(seeded["env"]).registry
    summary = reg.call(VIEWER, "portfolio_summary", {})
    assert summary["cases_by_status"] == {"discharged": 1} and summary["cost"]["actual"] == "1800.00"
    pathways = reg.call(VIEWER, "list_pathways", {})
    assert pathways[0]["name"] == "Hip replacement" and pathways[0]["cases"] == 1
    assert reg.call(VIEWER, "get_pathway", {"pathway_id": seeded["pathway"]})["items"][0]["unit_cost"] == "1500.00"
    by_pathway = reg.call(VIEWER, "variance_by_pathway", {})
    assert by_pathway[0]["avg_actual_los_discharged"] == 5.0
    cases = reg.call(ANALYST, "list_cases", {"status": "discharged"})
    assert cases[0]["case_code"] == "C-77" and cases[0]["los"] == {"expected": 3, "actual": 5, "variance": 2}
    detail = reg.call(ANALYST, "case_variance", {"case_id": seeded["case"]})
    assert detail["variable_cost"]["variance"] == "-1200.00"
    assert detail["actual_by_department"][0]["amount"] == "1800.00"
    assert detail["planned_by_department"][0]["amount"] == "1500.00"
    assert detail["variance_reasons"][0]["reason"] == "Awaiting rehab bed" and detail["notes_count"] == 1
    text = json.dumps([summary, cases, detail])
    for secret in ("PT-9911", "Avery", "Example", "hip pain", "morning calls"):
        assert secret not in text
    assert hashlib.sha256(seeded["path"].read_bytes()).hexdigest() == before


def test_roles_validation_and_entry_point(
    seeded: dict[str, Any], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    reg = build(seeded["env"]).registry
    with pytest.raises(ToolError, match="analyst"):
        reg.call(VIEWER, "case_variance", {"case_id": seeded["case"]})
    with pytest.raises(ToolError, match="unknown case"):
        reg.call(ANALYST, "case_variance", {"case_id": 404})
    with pytest.raises(ToolError, match="YYYY-MM-DD"):
        reg.call(ANALYST, "list_cases", {"as_of": "soon"})
    with pytest.raises(ToolError, match="unknown pathway"):
        reg.call(VIEWER, "get_pathway", {"pathway_id": 404})
    client = TestClient(create_app(build(seeded["env"])), base_url="http://127.0.0.1")
    me = client.get("/api/tools", headers={"Authorization": f"Bearer {seeded['token']}"}).json()
    assert me["principal"] == "app:cm1" and me["role"] == "analyst"
    for key, value in seeded["env"].items():
        monkeypatch.setenv(key, value)
    assert ai_main(["tools"]) == 0
    assert "case_variance" in capsys.readouterr().out


@pytest.mark.parametrize(
    "env",
    [
        {},
        {
            "REPO_AI_ENABLED": "1",
            "REPO_AI_DISABLED": "1",
            "REPO_AI_BASE_URL": "http://127.0.0.1:9/v1",
            "REPO_AI_MODEL": "m",
        },
    ],
)
def test_kill_switch_stops_adapter_before_database(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str], env: dict[str, str]
) -> None:
    missing = tmp_path / "never-opened.sqlite3"
    with pytest.raises(AIDisabledError):
        build({**env, "CASENDEX_DATABASE": str(missing)})
    monkeypatch.delenv("REPO_AI_ENABLED")
    monkeypatch.setenv("CASENDEX_DATABASE", str(missing))
    for key, value in env.items():
        monkeypatch.setenv(key, value)
    for argv in (["mcp"], ["web"], ["tools"]):
        assert ai_main(argv) == EXIT_DISABLED
    assert "AI access is disabled" in capsys.readouterr().err
    assert not missing.exists()

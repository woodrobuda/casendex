import pytest

from casendex.core import BadRequest, NotFound

PATHWAY = {"name": "Synthetic Surgery Pathway", "expected_los": 4, "expected_charges": "15000",
           "expected_fixed_cost": "5000.00", "expected_variable_cost": 6000, "expected_reimbursement": "9000",
           "items": [{"day": 0, "department": "OR", "category": "Procedure", "item": "Operating room",
                      "quantity": 2, "unit_cost": "700", "cost_type": "variable"}]}


def _case(rcm, **extra):
    data = {"case_code": "CASE-0001", "patient_code": "DEMO-0001", "first_name": "Avery", "last_name": "Example",
            "admission_date": "2026-01-10", "case_manager": "cm1", **extra}
    return rcm.create_case(data, "cm1")


def test_pathway_roundtrip(rcm):
    pw = rcm.create_pathway(PATHWAY, "cm1")
    assert pw["expected_charges"] == "15000.00" and pw["items"][0]["quantity"] == "2"
    assert rcm.list_pathways("cm1")[0]["name"] == "Synthetic Surgery Pathway"
    with pytest.raises(BadRequest):
        rcm.create_pathway({**PATHWAY, "name": "x", "items": [{"item": "y", "cost_type": "bogus"}]}, "cm1")
    with pytest.raises(NotFound):
        rcm.get_pathway(99, "cm1")


def test_case_inherits_pathway_estimates(rcm):
    pw = rcm.create_pathway(PATHWAY, "cm1")
    case = _case(rcm, pathway_id=pw["pathway_id"], estimated_charges="100")
    assert case["estimated_los"] == 4 and case["estimated_fixed_cost"] == "5000.00"
    assert case["estimated_charges"] == "100.00"  # explicit value wins


def test_case_validation(rcm):
    with pytest.raises(BadRequest):
        _case(rcm, discharge_date="2026-01-01")
    with pytest.raises(BadRequest):
        _case(rcm, pathway_id=42)
    with pytest.raises(BadRequest):
        _case(rcm, status="weird")
    with pytest.raises(BadRequest):
        rcm.create_case({"case_code": "X"}, "cm1")


def test_actuals_exact_and_variance(rcm):
    case = _case(rcm, estimated_variable_cost="1000", estimated_los=3)
    cid = case["case_id"]
    for _ in range(3):
        rcm.add_actual(cid, {"item": "Synthetic supply", "quantity": "1", "unit_cost": "0.10",
                             "cost_type": "variable", "service_date": "2026-01-11"}, "cm1")
    rcm.add_actual(cid, {"item": "Room", "quantity": "2.5", "unit_cost": "100.00", "cost_type": "fixed"}, "cm1")
    rcm.add_actual(cid, {"item": "Charge", "unit_cost": "50", "cost_type": "charge"}, "cm1")
    rcm.add_variance_reason(cid, "los", "Synthetic reason", "cm1")
    rcm.add_note(cid, "Synthetic note", "cm1")
    rcm.discharge(cid, "2026-01-14", "cm1")
    v = rcm.variance(cid, "cm1")["variance"]
    assert v["variable_cost"] == {"expected": "1000.00", "actual": "0.30", "variance": "-999.70"}
    assert v["fixed_cost"]["actual"] == "250.00" and v["charges"]["actual"] == "50.00"
    assert v["los"] == {"expected": 3, "actual": 4, "variance": 1, "basis": "discharge"}
    assert v["reimbursement"]["actual"] is None
    assert len(v["actual_items"]) == 5 and len(v["notes"]) == 1 and len(v["variance_reasons"]) == 1


def test_open_case_los_as_of(rcm):
    cid = _case(rcm)["case_id"]
    assert rcm.variance(cid, "cm1", as_of="2026-01-14")["variance"]["los"]["actual"] == 4


def test_variance_reason_audited(rcm):
    cid = _case(rcm)["case_id"]
    rcm.add_variance_reason(cid, "charges", "Synthetic", "cm2")
    assert any(e["action"] == "add_variance_reason" and e["actor"] == "cm2" for e in rcm.audit_events("case", cid))
    with pytest.raises(BadRequest):
        rcm.add_variance_reason(cid, "bogus", "x", "cm2")
    with pytest.raises(BadRequest):
        rcm.add_note(cid, "   ", "cm2")


def test_list_cases_filters_and_limit(rcm):
    for i in range(5):
        rcm.create_case({"case_code": f"C-{i}", "admission_date": f"2026-01-{10 + i}",
                         "case_manager": "cm1" if i % 2 else "cm2"}, "cm1")
    assert len(rcm.list_cases("cm1", case_manager="cm1")) == 2
    assert len(rcm.list_cases("cm1", limit=3)) == 3
    with pytest.raises(BadRequest):
        rcm.list_cases("cm1", status="nope")


def test_reads_audited(rcm):
    cid = _case(rcm)["case_id"]
    rcm.get_case(cid, "viewer")
    assert any(e["actor"] == "viewer" and e["action"] == "read_case" for e in rcm.audit_events("case", cid))

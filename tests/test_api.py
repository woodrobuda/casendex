def test_auth_roles_and_flow(api, rcm):
    t = api.tokens
    assert api.call("GET", "/health")[0] == 200
    assert api.call("GET", "/cases")[0] == 401
    assert api.call("POST", "/cases", {"case_code": "A", "admission_date": "2026-01-01"}, token=t["read"])[0] == 403
    status, case, _ = api.call("POST", "/cases", {"case_code": "A", "admission_date": "2026-01-01"},
                               token=t["write"], headers={"X-Actor": "spoof"})
    assert status == 201
    assert {e["actor"] for e in rcm.audit_events("case", case["case_id"])} == {"write-user"}
    cid, w = case["case_id"], t["write"]
    assert api.call("POST", f"/cases/{cid}/actual-items", {"item": "x", "unit_cost": "1.25"}, token=w)[0] == 201
    assert api.call("POST", f"/cases/{cid}/notes", {"note": "Synthetic"}, token=w)[0] == 201
    assert api.call("POST", f"/cases/{cid}/variance-reasons", {"metric": "los", "reason": "r"}, token=w)[0] == 201
    assert api.call("POST", f"/cases/{cid}/discharge", {"discharge_date": "2026-01-03"}, token=w)[0] == 200
    status, v, _ = api.call("GET", f"/cases/{cid}/variance", token=t["read"])
    assert status == 200 and v["variance"]["variable_cost"]["actual"] == "1.25" and v["variance"]["los"]["actual"] == 2
    assert api.call("GET", "/audit", token=t["write"])[0] == 403
    assert api.call("GET", "/audit", token=t["admin"])[0] == 200


def test_errors(api):
    t = api.tokens["write"]
    assert api.call("GET", "/cases/9999", token=t)[0] == 404
    assert api.call("GET", "/cases?limit=0", token=t)[0] == 400
    assert api.call("POST", "/cases", {"case_code": "A", "admission_date": "nope"}, token=t)[0] == 400
    assert api.call("POST", "/pathways", {"name": "P", "expected_charges": "-1"}, token=t)[0] == 400
    assert api.call("POST", "/cases", raw=b"[]", token=t)[0] == 400
    assert api.call("POST", "/cases", {"case_code": "D", "admission_date": "2026-01-01"}, token=t)[0] == 201
    assert api.call("POST", "/cases", {"case_code": "D", "admission_date": "2026-01-01"}, token=t)[0] == 409
    assert api.call("PUT", "/cases", token=t)[0] == 405

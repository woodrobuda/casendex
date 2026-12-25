// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use std::collections::HashMap;

use axum::body::{to_bytes, Body};
use axum::http::Request;
use casendex::ai::{self, Principal, Tool};
use casendex::html::{self, Slot};
use casendex::httpapi::router;
use casendex::money::{fmt, fmt_qty, length_of_stay, line_cents, to_cents, to_milli};
use casendex::pages::rcm_app;
use casendex::store::bind_allowed;
use casendex::util::{parse_bool, parse_int, parse_text, scrub};
use casendex::{Clock, Rcm};
use serde_json::{json, Value};
use tower::ServiceExt;

fn clock() -> Clock {
    Clock::fixed("2026-01-15T12:00:00+00:00")
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("rcm-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

async fn open(name: &str) -> Rcm {
    Rcm::open(temp(name).join("rcm.sqlite3"), clock())
        .await
        .unwrap()
}

async fn http(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (u16, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let req = if let Some(body) = body {
        let raw = body.to_string();
        builder
            .header("content-type", "application/json")
            .header("content-length", raw.len())
            .body(Body::from(raw))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    };
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    let bytes = to_bytes(res.into_body(), 2_000_000).await.unwrap();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, value)
}

#[test]
fn money_and_los_match_python() {
    assert_eq!(to_cents(&json!("12.34"), "x").unwrap(), 1234);
    assert_eq!(to_cents(&json!(15000), "x").unwrap(), 1_500_000);
    assert_eq!(to_cents(&json!("0.1"), "x").unwrap(), 10);
    assert_eq!(to_cents(&Value::Null, "x").unwrap(), 0);
    for bad in [
        json!("-1"),
        json!("1.234"),
        json!("abc"),
        json!("NaN"),
        json!(true),
    ] {
        assert!(to_cents(&bad, "x").is_err(), "{bad}");
    }
    assert_eq!(
        (0..3)
            .map(|_| line_cents(1000, to_cents(&json!("0.10"), "x").unwrap()))
            .sum::<i64>(),
        30
    );
    assert_eq!(
        line_cents(
            to_milli(&json!("2.5"), "q").unwrap(),
            to_cents(&json!("0.03"), "c").unwrap()
        ),
        8
    );
    assert_eq!(fmt(Some(1234)).as_deref(), Some("12.34"));
    assert_eq!(fmt(Some(-5)).as_deref(), Some("-0.05"));
    assert_eq!(fmt(None), None);
    assert_eq!(fmt_qty(2500), "2.5");
    assert_eq!(fmt_qty(1000), "1");
    for bad in [json!("-1"), json!("0.0001"), json!("x"), json!(true)] {
        assert!(to_milli(&bad, "q").is_err());
    }
    assert_eq!(length_of_stay("2026-01-10", Some("2026-01-14"), None), 4);
    assert_eq!(length_of_stay("2026-01-10", None, Some("2026-01-14")), 4);
    assert_eq!(length_of_stay("2026-01-10", Some("2026-01-10"), None), 0);
    assert_eq!(length_of_stay("2026-01-10", None, Some("2026-01-09")), 0);
}

#[test]
fn parse_bool_int_text_and_scrub() {
    assert!(parse_bool(&json!(true), "v").unwrap());
    assert!(!parse_bool(&json!("false"), "v").unwrap());
    assert!(parse_bool(&json!("maybe"), "v").is_err());
    assert_eq!(parse_int(&json!("5"), "x", Some(1), Some(10)).unwrap(), 5);
    assert!(parse_int(&json!("0"), "x", Some(1), Some(10)).is_err());
    assert_eq!(parse_text(&json!("  ok "), "f", 2000, false).unwrap(), "ok");
    assert!(parse_text(&json!("a\u{0000}b"), "f", 2000, false).is_err());
    assert_eq!(
        scrub(&json!({"ssn":"x","a":1,"nested":{"password":"p","b":2}})),
        json!({"a":1,"nested":{"b":2}})
    );
    assert!(bind_allowed("0.0.0.0", false, false).is_err());
    assert!(bind_allowed("127.0.0.1", false, false).is_ok());
}

#[tokio::test]
async fn pathways_cases_variance_and_audit() {
    let rcm = open("svc").await;
    let pw = rcm.create_pathway(&json!({
        "name": "Synthetic Surgery Pathway", "expected_los": 4, "expected_charges": "15000",
        "expected_fixed_cost": "5000.00", "expected_variable_cost": 6000, "expected_reimbursement": "9000",
        "items": [{"day": 0, "department": "OR", "category": "Procedure", "item": "Operating room", "quantity": 2, "unit_cost": "700", "cost_type": "variable"}]
    }), "cm1").await.unwrap();
    assert_eq!(pw["expected_charges"], "15000.00");
    assert_eq!(pw["items"][0]["quantity"], "2");
    assert_eq!(
        rcm.list_pathways("cm1").await.unwrap()[0]["name"],
        "Synthetic Surgery Pathway"
    );
    assert!(rcm
        .create_pathway(
            &json!({"name":"x","items":[{"item":"y","cost_type":"bogus"}]}),
            "cm1"
        )
        .await
        .is_err());
    assert!(rcm.get_pathway(99, "cm1").await.is_err());
    let case = rcm.create_case(&json!({
        "case_code": "CASE-0001", "patient_code": "DEMO-0001", "first_name": "Avery", "last_name": "Example",
        "admission_date": "2026-01-10", "case_manager": "cm1", "pathway_id": pw["pathway_id"], "estimated_charges": "100"
    }), "cm1").await.unwrap();
    assert_eq!(case["estimated_los"], 4);
    assert_eq!(case["estimated_fixed_cost"], "5000.00");
    assert_eq!(case["estimated_charges"], "100.00");
    assert!(rcm
        .create_case(
            &json!({"case_code":"Z","admission_date":"2026-01-10","discharge_date":"2026-01-01"}),
            "cm1"
        )
        .await
        .is_err());
    let plain = rcm.create_case(&json!({
        "case_code": "CASE-VAR", "admission_date": "2026-01-10", "estimated_variable_cost": "1000", "estimated_los": 3
    }), "cm1").await.unwrap();
    let cid = plain["case_id"].as_i64().unwrap();
    for _ in 0..3 {
        rcm.add_actual(cid, &json!({"item":"Synthetic supply","quantity":"1","unit_cost":"0.10","cost_type":"variable","service_date":"2026-01-11"}), "cm1").await.unwrap();
    }
    rcm.add_actual(
        cid,
        &json!({"item":"Room","quantity":"2.5","unit_cost":"100.00","cost_type":"fixed"}),
        "cm1",
    )
    .await
    .unwrap();
    rcm.add_actual(
        cid,
        &json!({"item":"Charge","unit_cost":"50","cost_type":"charge"}),
        "cm1",
    )
    .await
    .unwrap();
    rcm.add_variance_reason(cid, &json!("los"), &json!("Synthetic reason"), "cm1")
        .await
        .unwrap();
    rcm.add_note(cid, &json!("Synthetic note"), "cm1")
        .await
        .unwrap();
    rcm.discharge(cid, &json!("2026-01-14"), "cm1")
        .await
        .unwrap();
    let v = rcm.variance(cid, "cm1", None).await.unwrap();
    assert_eq!(
        v["variance"]["variable_cost"],
        json!({"expected":"1000.00","actual":"0.30","variance":"-999.70"})
    );
    assert_eq!(v["variance"]["fixed_cost"]["actual"], "250.00");
    assert_eq!(v["variance"]["charges"]["actual"], "50.00");
    assert_eq!(
        v["variance"]["los"],
        json!({"expected":3,"actual":4,"variance":1,"basis":"discharge"})
    );
    assert!(v["variance"]["reimbursement"]["actual"].is_null());
    assert_eq!(v["variance"]["actual_items"].as_array().unwrap().len(), 5);
    let open = rcm
        .create_case(
            &json!({"case_code":"OPEN","admission_date":"2026-01-10"}),
            "cm1",
        )
        .await
        .unwrap();
    assert_eq!(
        rcm.variance(open["case_id"].as_i64().unwrap(), "cm1", Some("2026-01-14"))
            .await
            .unwrap()["variance"]["los"]["actual"],
        4
    );
    rcm.add_variance_reason(cid, &json!("charges"), &json!("Synthetic"), "cm2")
        .await
        .unwrap();
    let events = rcm
        .audit_events(Some("case"), Some(&cid.to_string()), 100)
        .await
        .unwrap();
    assert!(events
        .iter()
        .any(|e| e["action"] == "add_variance_reason" && e["actor"] == "cm2"));
    assert!(rcm
        .add_variance_reason(cid, &json!("bogus"), &json!("x"), "cm2")
        .await
        .is_err());
    assert!(rcm.add_note(cid, &json!("   "), "cm2").await.is_err());
    for i in 0..5 {
        rcm.create_case(&json!({"case_code": format!("C-{i}"), "admission_date": format!("2026-01-{}", 10+i), "case_manager": if i % 2 == 1 {"cm1"} else {"cm2"}}), "cm1").await.unwrap();
    }
    assert_eq!(
        rcm.list_cases("cm1", None, Some("cm1"), &json!(200))
            .await
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        rcm.list_cases("cm1", None, None, &json!(3))
            .await
            .unwrap()
            .len(),
        3
    );
    assert!(rcm
        .list_cases("cm1", Some("nope"), None, &json!(200))
        .await
        .is_err());
    rcm.get_case(cid, "viewer").await.unwrap();
    let reads = rcm
        .audit_events(Some("case"), Some(&cid.to_string()), 100)
        .await
        .unwrap();
    assert!(reads
        .iter()
        .any(|e| e["actor"] == "viewer" && e["action"] == "read_case"));
}

#[tokio::test]
async fn tokens_http_roles_and_errors() {
    let rcm = open("http").await;
    let token = rcm.create_token("alice", "write").await.unwrap();
    let stored = rcm.list_tokens().await.unwrap();
    assert!(!stored.iter().any(|t| t.to_string().contains(&token)));
    let principal = rcm.authenticate(&token).await.unwrap().unwrap();
    assert_eq!(principal.actor, "alice");
    assert!(principal.has("read") && !principal.has("admin"));
    rcm.revoke_token(principal.token_id).await.unwrap();
    assert!(rcm.authenticate(&token).await.unwrap().is_none());
    assert!(rcm.create_token("bad actor!", "read").await.is_err());

    let read = rcm.create_token("read-user", "read").await.unwrap();
    let write = rcm.create_token("write-user", "write").await.unwrap();
    let admin = rcm.create_token("admin-user", "admin").await.unwrap();
    let app = router(rcm.clone(), false);
    assert_eq!(http(&app, "GET", "/health", None, None).await.0, 200);
    assert_eq!(http(&app, "GET", "/cases", None, None).await.0, 401);
    assert_eq!(
        http(
            &app,
            "POST",
            "/cases",
            Some(&read),
            Some(json!({"case_code":"A","admission_date":"2026-01-01"}))
        )
        .await
        .0,
        403
    );
    let (status, case) = http(
        &app,
        "POST",
        "/cases",
        Some(&write),
        Some(json!({"case_code":"A","admission_date":"2026-01-01"})),
    )
    .await;
    assert_eq!(status, 201);
    let cid = case["case_id"].as_i64().unwrap();
    let actors: Vec<_> = rcm
        .audit_events(Some("case"), Some(&cid.to_string()), 20)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e["actor"].clone())
        .collect();
    assert!(actors.iter().all(|a| a == "write-user"));
    assert_eq!(
        http(
            &app,
            "POST",
            &format!("/cases/{cid}/actual-items"),
            Some(&write),
            Some(json!({"item":"x","unit_cost":"1.25"}))
        )
        .await
        .0,
        201
    );
    assert_eq!(
        http(
            &app,
            "POST",
            &format!("/cases/{cid}/notes"),
            Some(&write),
            Some(json!({"note":"Synthetic"}))
        )
        .await
        .0,
        201
    );
    assert_eq!(
        http(
            &app,
            "POST",
            &format!("/cases/{cid}/variance-reasons"),
            Some(&write),
            Some(json!({"metric":"los","reason":"r"}))
        )
        .await
        .0,
        201
    );
    assert_eq!(
        http(
            &app,
            "POST",
            &format!("/cases/{cid}/discharge"),
            Some(&write),
            Some(json!({"discharge_date":"2026-01-03"}))
        )
        .await
        .0,
        200
    );
    let (status, v) = http(
        &app,
        "GET",
        &format!("/cases/{cid}/variance"),
        Some(&read),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(v["variance"]["variable_cost"]["actual"], "1.25");
    assert_eq!(v["variance"]["los"]["actual"], 2);
    assert_eq!(http(&app, "GET", "/audit", Some(&write), None).await.0, 403);
    assert_eq!(http(&app, "GET", "/audit", Some(&admin), None).await.0, 200);
    assert_eq!(
        http(&app, "GET", "/cases/9999", Some(&write), None).await.0,
        404
    );
    assert_eq!(
        http(&app, "GET", "/cases?limit=0", Some(&write), None)
            .await
            .0,
        400
    );
    assert_eq!(
        http(
            &app,
            "POST",
            "/cases",
            Some(&write),
            Some(json!({"case_code":"A2","admission_date":"nope"}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        http(
            &app,
            "POST",
            "/pathways",
            Some(&write),
            Some(json!({"name":"P","expected_charges":"-1"}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        http(
            &app,
            "POST",
            "/cases",
            Some(&write),
            Some(json!({"case_code":"D","admission_date":"2026-01-01"}))
        )
        .await
        .0,
        201
    );
    assert_eq!(
        http(
            &app,
            "POST",
            "/cases",
            Some(&write),
            Some(json!({"case_code":"D","admission_date":"2026-01-01"}))
        )
        .await
        .0,
        409
    );
    assert_eq!(http(&app, "PUT", "/cases", Some(&write), None).await.0, 405);
}

#[tokio::test]
async fn ui_pages_roles_and_escape() {
    let rcm = open("ui").await;
    let read = rcm.create_token("read-analyst", "read").await.unwrap();
    let write = rcm.create_token("write-analyst", "write").await.unwrap();
    let admin = rcm.create_token("admin-analyst", "admin").await.unwrap();
    let pathway = rcm.create_pathway(&json!({"name":"Knee <b>replacement</b>","expected_los":3,"expected_charges":"9000.00","expected_fixed_cost":"2000","expected_variable_cost":"3000","items":[{"day":0,"item":"Pre-op labs","quantity":1,"unit_cost":"120.00"}]}), "seed").await.unwrap();
    let case = rcm.create_case(&json!({"case_code":"SYN-001","first_name":"Ola","last_name":"Venn","admission_date":"2026-11-01","pathway_id": pathway["pathway_id"], "case_manager":"cm-ada"}), "seed").await.unwrap();
    let app = rcm_app(rcm.clone());
    let cookie = ui_login(&app, &read).await;
    let (status, home) = ui_get(&app, "/", &cookie).await;
    assert_eq!(status, 200);
    assert!(home.contains("Open cases") && home.contains("/reports/variance"));
    let (_, list) = ui_get(&app, "/pathways", &cookie).await;
    assert!(
        list.contains("Knee &lt;b&gt;replacement&lt;/b&gt;")
            && !list.contains("<b>replacement</b>")
    );
    let (_, detail) = ui_get(
        &app,
        &format!("/pathways/{}", pathway["pathway_id"]),
        &cookie,
    )
    .await;
    assert!(detail.contains("Pre-op labs") && detail.contains("$120.00"));
    let (_, case_html) = ui_get(&app, &format!("/cases/{}", case["case_id"]), &cookie).await;
    assert!(case_html.contains("Expected versus actual"));
    assert!(!case_html.contains("/resources") && !case_html.contains("/discharge"));
    assert_eq!(ui_get(&app, "/cases/new", &cookie).await.0, 403);
    assert_eq!(ui_get(&app, "/audit", &cookie).await.0, 403);
    let (_, report) = ui_get(&app, "/reports/variance", &cookie).await;
    assert!(report.contains("SYN-001") && report.contains("Variance by case (1)"));
    let wcookie = ui_login(&app, &write).await;
    let page = format!("/cases/{}", case["case_id"]);
    let csrf = csrf_of(&ui_get(&app, &page, &wcookie).await.1);
    assert_eq!(
        ui_post(
            &app,
            &format!("{page}/resources"),
            &wcookie,
            &format!("csrf={csrf}&item=MRI&quantity=1&unit_cost=1500.00&cost_type=variable&day=1")
        )
        .await
        .0,
        303
    );
    let csrf = csrf_of(&ui_get(&app, &page, &wcookie).await.1);
    assert_eq!(
        ui_post(
            &app,
            &format!("{page}/variance-reasons"),
            &wcookie,
            &format!("csrf={csrf}&metric=variable_cost&reason=Unplanned+imaging")
        )
        .await
        .0,
        303
    );
    let csrf = csrf_of(&ui_get(&app, &page, &wcookie).await.1);
    assert_eq!(
        ui_post(
            &app,
            &format!("{page}/discharge"),
            &wcookie,
            &format!("csrf={csrf}&discharge_date=2026-11-06")
        )
        .await
        .0,
        400
    );
    let csrf = csrf_of(&ui_get(&app, &page, &wcookie).await.1);
    assert_eq!(
        ui_post(
            &app,
            &format!("{page}/discharge"),
            &wcookie,
            &format!("csrf={csrf}&discharge_date=2026-11-06&confirm=yes&reason=Goals+met")
        )
        .await
        .0,
        303
    );
    let report = rcm
        .variance(case["case_id"].as_i64().unwrap(), "t", None)
        .await
        .unwrap();
    assert_eq!(report["case"]["status"], "discharged");
    assert_eq!(report["variance"]["los"]["variance"], 2);
    let (_, shown) = ui_get(&app, &page, &wcookie).await;
    assert!(shown.contains("Unplanned imaging") && shown.contains("MRI") && shown.contains("+2"));
    let acookie = ui_login(&app, &admin).await;
    let (status, audit) = ui_get(&app, "/audit", &acookie).await;
    assert_eq!(status, 200);
    assert!(audit.contains("create_case") && !audit.contains("Venn"));
    assert_eq!(ui_get(&app, "/cases/999999", &wcookie).await.0, 404);
}

#[test]
fn html_escape_and_links() {
    let out = html::render(
        "<p>{a}</p>",
        &[("a", Slot::Text("<script>alert(1)</script>\"'".into()))],
    )
    .unwrap();
    assert!(!out.as_str().contains("<script>") && out.as_str().contains("&lt;script&gt;"));
    assert!(html::link("https://evil.example/", "x", &[]).is_err());
}

#[test]
fn ai_kill_switch_and_read_only_tools() {
    assert!(!ai::ai_enabled(&HashMap::new()));
    let mut on = HashMap::new();
    on.insert("REPO_AI_ENABLED".into(), "1".into());
    assert!(ai::ai_enabled(&on));
    on.insert("REPO_AI_DISABLED".into(), "1".into());
    assert!(!ai::ai_enabled(&on));
    assert!(ai::endpoint_allowed("http://api.example.org/v1", true).is_err());
    assert!(ai::endpoint_allowed("https://api.example.org/v1", false).is_err());
    assert!(ai::endpoint_allowed("http://127.0.0.1:9/v1", false).is_ok());
    assert!(Tool::new(
        "create_case",
        "no",
        "viewer",
        json!({"type":"object","properties":{},"additionalProperties":false}),
        |_, _| Ok(json!({}))
    )
    .is_err());
    let redactor = ai::Redactor::new(&["first_name"]);
    let cleaned = redactor.value(&json!({"first_name":"Avery","note":"ssn 219-09-9999"}));
    assert_eq!(cleaned["first_name"], "[REDACTED]");
    assert!(!cleaned.to_string().contains("219-09-9999"));
}

#[tokio::test]
async fn ai_tools_mask_and_do_not_write() {
    let dir = temp("ai");
    let path = dir.join("rcm.sqlite3");
    let rcm = Rcm::open(&path, clock()).await.unwrap();
    let pathway = rcm.create_pathway(&json!({"name":"Hip replacement","expected_los":3,"expected_charges":"9000.00","expected_fixed_cost":"2000","expected_variable_cost":"3000","items":[{"day":1,"department":"Surgery","item":"Implant","unit_cost":"1500.00","cost_type":"variable"}]}), "seed").await.unwrap();
    let case = rcm.create_case(&json!({"case_code":"C-77","patient_code":"PT-9911","first_name":"Avery","last_name":"Example","admission_date":"2026-01-01","discharge_date":"2026-01-06","pathway_id": pathway["pathway_id"], "estimated_los":3, "estimated_charges":"9000", "chief_complaint":"left hip pain", "payor_code":"P1"}), "seed").await.unwrap();
    rcm.add_actual(case["case_id"].as_i64().unwrap(), &json!({"department":"Surgery","item":"Implant","unit_cost":"1800.00","cost_type":"variable"}), "seed").await.unwrap();
    rcm.add_note(
        case["case_id"].as_i64().unwrap(),
        &json!("Patient Avery prefers morning calls"),
        "seed",
    )
    .await
    .unwrap();
    rcm.add_variance_reason(
        case["case_id"].as_i64().unwrap(),
        &json!("los"),
        &json!("Awaiting rehab bed"),
        "seed",
    )
    .await
    .unwrap();
    let before = std::fs::read(&path).unwrap();
    let mut env = HashMap::new();
    env.insert("REPO_AI_ENABLED".into(), "1".into());
    let runtime = ai::build_runtime(&rcm, &env).unwrap();
    let viewer = Principal {
        id: "viewer-1".into(),
        role: "viewer".into(),
        channel: "test".into(),
    };
    let analyst = Principal {
        id: "analyst-1".into(),
        role: "analyst".into(),
        channel: "test".into(),
    };
    let summary = runtime
        .registry
        .call(&viewer, "portfolio_summary", &json!({}))
        .unwrap();
    assert_eq!(summary["cost"]["actual"], "1800.00");
    let pathways = runtime
        .registry
        .call(&viewer, "list_pathways", &json!({}))
        .unwrap();
    assert_eq!(pathways[0]["name"], "Hip replacement");
    let detail = runtime
        .registry
        .call(
            &analyst,
            "case_variance",
            &json!({"case_id": case["case_id"]}),
        )
        .unwrap();
    assert_eq!(detail["variable_cost"]["variance"], "-1200.00");
    assert_eq!(detail["notes_count"], 1);
    let text = format!("{summary}{detail}");
    for secret in ["PT-9911", "Avery", "Example", "hip pain", "morning calls"] {
        assert!(!text.contains(secret), "{secret}");
    }
    assert!(runtime
        .registry
        .call(
            &viewer,
            "case_variance",
            &json!({"case_id": case["case_id"]})
        )
        .is_err());
    let explained = runtime
        .registry
        .call(
            &analyst,
            "explain_variance",
            &json!({"case_id": case["case_id"]}),
        )
        .unwrap();
    assert_eq!(explained["status"], "proposed_not_applied");
    let draft = runtime
        .registry
        .call(&analyst, "draft_variance_narrative", &json!({}))
        .unwrap();
    assert_eq!(draft["written"], false);
    let drift = runtime
        .registry
        .call(&analyst, "watch_pathway_drift", &json!({}))
        .unwrap();
    assert_eq!(drift["advisory"], true);
    let outliers = runtime
        .registry
        .call(&analyst, "summarize_outliers", &json!({}))
        .unwrap();
    assert_eq!(outliers["advisory"], true);
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[tokio::test]
async fn disabled_ai_cli_exits_before_opening_a_database() {
    let dir = temp("cli-ai");
    let db = dir.join("never.sqlite3");
    let exe = env!("CARGO_BIN_EXE_casendex");
    let out = std::process::Command::new(exe)
        .args(["--database", db.to_str().unwrap(), "ai", "tools"])
        .env_remove("REPO_AI_ENABLED")
        .env("REPO_AI_DISABLED", "1")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out.stderr).contains("AI access is disabled"));
    assert!(!db.exists());
}

async fn ui_login(app: &std::sync::Arc<casendex::webui::UiApp>, token: &str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let router = app.router();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    let form = format!("token={token}");
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let req = format!("POST /login HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{form}", form.len());
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf);
    text.lines()
        .find(|l| l.to_ascii_lowercase().starts_with("set-cookie:"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().split(';').next().unwrap_or("").to_string())
        .unwrap_or_default()
}

async fn ui_get(
    app: &std::sync::Arc<casendex::webui::UiApp>,
    path: &str,
    cookie: &str,
) -> (u16, String) {
    ui_exchange(app, "GET", path, cookie, None).await
}

async fn ui_post(
    app: &std::sync::Arc<casendex::webui::UiApp>,
    path: &str,
    cookie: &str,
    form: &str,
) -> (u16, String) {
    ui_exchange(app, "POST", path, cookie, Some(form)).await
}

async fn ui_exchange(
    app: &std::sync::Arc<casendex::webui::UiApp>,
    method: &str,
    path: &str,
    cookie: &str,
    form: Option<&str>,
) -> (u16, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let router = app.router();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let req = if let Some(form) = form {
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: {cookie}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{form}", form.len())
    } else {
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n")
    };
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).into_owned();
    let status = text
        .split_whitespace()
        .nth(1)
        .unwrap_or("0")
        .parse()
        .unwrap_or(0);
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

fn csrf_of(html: &str) -> String {
    let marker = "name=\"csrf\" value=\"";
    let start = html.find(marker).map(|i| i + marker.len()).unwrap_or(0);
    html[start..].split('"').next().unwrap_or("").to_string()
}

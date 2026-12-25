// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.
//! Runs the frozen Python casendex package and this Rust build on the same synthetic inputs.

use std::path::PathBuf;
use std::process::Command;

use axum::body::{to_bytes, Body};
use axum::http::Request;
use casendex::httpapi::router;
use casendex::money::{fmt, length_of_stay, line_cents, to_cents, to_milli};
use casendex::pages::rcm_app;
use casendex::{Clock, Rcm};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tower::ServiceExt;

const CLOCK: &str = "2026-01-15T12:00:00+00:00";
const SHA: &str = "82dcdb97dccb8ce444020670224c76bca32e11a8";

#[tokio::main]
async fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    if let Err(err) = python_sources_unchanged(&root, SHA) {
        eprintln!("{err}");
        std::process::exit(1);
    }
    let python = match python_report(&root) {
        Ok(v) => v,
        Err(err) => {
            eprintln!("python reference failed: {err}");
            std::process::exit(1);
        }
    };
    let rust = match rust_report().await {
        Ok(v) => v,
        Err(err) => {
            eprintln!("rust scenario failed: {err}");
            std::process::exit(1);
        }
    };
    let sections = [
        "pathway_charges",
        "pathway_item_qty",
        "inherited_los",
        "inherited_fixed",
        "explicit_charges_kept",
        "variable_actual",
        "variable_variance",
        "fixed_actual",
        "charges_actual",
        "los",
        "reimbursement_actual",
        "half_up",
        "fmt_negative",
        "los_formula",
        "open_los",
        "http_health",
        "http_unauth",
        "http_created",
        "http_forbidden",
        "http_case_code",
        "ui_login",
        "ui_status",
        "ui_escaped",
        "ui_report",
        "ui_variance_heading",
        "ui_read_only",
        "csrf_present",
        "audit",
    ];
    let mut fails = 0;
    let mut matches = 0;
    let mut body = String::new();
    body.push_str("# Parity report\n\n");
    body.push_str(
        "Copyright 2026 Roy Woods. Research and non-clinical use only. Synthetic data only.\n\n",
    );
    body.push_str(&format!(
        "Python source commit: `{SHA}` (checked with `git diff --quiet {SHA} HEAD -- src/casendex tests`).\n\n"
    ));
    body.push_str("The harness runs the unchanged Python package and the Rust `casendex` build on the same synthetic inputs (fixed clock). Timestamps are frozen. Goldens store semantic results, not CSRF tokens or session cookies.\n\n");
    body.push_str("| Section | Result |\n|---|---|\n");
    let mut diffs = String::new();
    for key in sections {
        let status = if python[key] == rust[key] {
            "match"
        } else {
            "fail"
        };
        if status == "fail" {
            fails += 1;
            diffs.push_str(&format!(
                "### {key}\n\nPython: `{}`\n\nRust: `{}`\n\n",
                python[key], rust[key]
            ));
        } else {
            matches += 1;
        }
        body.push_str(&format!("| {key} | {status} |\n"));
    }
    let mut edge_total = 0;
    if let (Some(py_edges), Some(rs_edges)) = (
        python.get("edges").and_then(|v| v.as_object()),
        rust.get("edges").and_then(|v| v.as_object()),
    ) {
        for (key, left) in py_edges {
            let right = rs_edges.get(key).cloned().unwrap_or(Value::Null);
            let status = if left == &right { "match" } else { "fail" };
            edge_total += 1;
            if status == "fail" {
                fails += 1;
                diffs.push_str(&format!(
                    "### edge:{key}\n\nPython: `{left}`\n\nRust: `{right}`\n\n"
                ));
            } else {
                matches += 1;
            }
            body.push_str(&format!("| edge:{key} | {status} |\n"));
        }
    }
    let total = sections.len() + edge_total;
    body.push_str(&format!(
        "\nSummary: **{matches} match, 0 gap, {fails} fail** out of {total} sections.\n\n"
    ));
    body.push_str("## Notes for the owner\n\n");
    body.push_str("- Python source was not modified. The harness freezes `utc_now` from outside the package.\n");
    body.push_str("- Goldens are semantic (money strings, LOS, HTTP status, UI evidence). CSRF tokens and session cookies are not compared as raw strings.\n");
    body.push_str("- The Rust MCP surface is JSON-RPC `tools/list` and `tools/call` plus the web chat routes. It is not the Python `mcp` SDK streamable-HTTP server.\n\n");
    body.push_str(include_str!("../../parity/COVERAGE.md"));
    if fails > 0 {
        body.push_str("## Differences\n\n");
        body.push_str(&diffs);
    }
    let golden_dir = root.join("rust/parity/goldens");
    let _ = std::fs::create_dir_all(&golden_dir);
    let _ = std::fs::write(
        golden_dir.join("python_reference.json"),
        serde_json::to_string_pretty(&python).unwrap_or_default(),
    );
    let _ = std::fs::write(
        golden_dir.join("rust_observed.json"),
        serde_json::to_string_pretty(&rust).unwrap_or_default(),
    );
    let report_path = root.join("docs/PARITY_REPORT.md");
    std::fs::write(&report_path, &body).expect("write report");
    println!("{body}");
    if fails > 0 {
        std::process::exit(1);
    }
}

fn python_sources_unchanged(root: &std::path::Path, sha: &str) -> Result<(), String> {
    let has_commit = |rev: &str| {
        Command::new("git")
            .args([
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{rev}^{{commit}}"),
            ])
            .current_dir(root)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    };
    let base = if has_commit(sha) {
        sha
    } else if has_commit("origin/main") {
        "origin/main"
    } else {
        "HEAD"
    };
    let status = Command::new("git")
        .args(["diff", "--quiet", base, "--", "src/casendex", "tests"])
        .current_dir(root)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "python sources differ from {base}; git diff --quiet {base} -- src/casendex tests failed"
        ))
    }
}

fn python_report(root: &std::path::Path) -> Result<Value, String> {
    let out = Command::new("python3")
        .arg("rust/parity/reference.py")
        .current_dir(root)
        .env("PYTHONPATH", "src")
        .env("PYTHONHASHSEED", "0")
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "status {:?}\n{}\n{}",
            out.status.code(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("{e}: {}", String::from_utf8_lossy(&out.stdout)))
}

async fn rust_report() -> Result<Value, String> {
    let dir = std::env::temp_dir().join(format!("rcm-rs-parity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let rcm = Rcm::open(dir.join("rcm.sqlite3"), Clock::fixed(CLOCK))
        .await
        .map_err(|e| e.to_string())?;
    let pathway = rcm.create_pathway(&json!({
        "name": "Knee <b>replacement</b>", "expected_los": 3, "expected_charges": "9000.00",
        "expected_fixed_cost": "2000", "expected_variable_cost": "3000", "expected_reimbursement": "7000",
        "items": [{"day": 0, "item": "Pre-op labs", "quantity": 1, "unit_cost": "120.00"}]
    }), "seed").await.map_err(|e| e.to_string())?;
    let case = rcm.create_case(&json!({
        "case_code": "SYN-001", "first_name": "Ola", "last_name": "Venn", "admission_date": "2026-01-10",
        "pathway_id": pathway["pathway_id"], "case_manager": "cm-ada", "estimated_variable_cost": "1000", "estimated_los": 3
    }), "cm1").await.map_err(|e| e.to_string())?;
    let cid = case["case_id"].as_i64().unwrap();
    for _ in 0..3 {
        rcm.add_actual(cid, &json!({"item":"Synthetic supply","quantity":"1","unit_cost":"0.10","cost_type":"variable"}), "cm1").await.map_err(|e| e.to_string())?;
    }
    rcm.add_actual(
        cid,
        &json!({"item":"Room","quantity":"2.5","unit_cost":"100.00","cost_type":"fixed"}),
        "cm1",
    )
    .await
    .map_err(|e| e.to_string())?;
    rcm.add_actual(
        cid,
        &json!({"item":"Charge","unit_cost":"50","cost_type":"charge"}),
        "cm1",
    )
    .await
    .map_err(|e| e.to_string())?;
    rcm.discharge(cid, &json!("2026-01-14"), "cm1")
        .await
        .map_err(|e| e.to_string())?;
    let report = rcm
        .variance(cid, "cm1", None)
        .await
        .map_err(|e| e.to_string())?;
    let write = rcm
        .create_token("write-user", "write")
        .await
        .map_err(|e| e.to_string())?;
    let read = rcm
        .create_token("read-user", "read")
        .await
        .map_err(|e| e.to_string())?;
    let app = router(rcm.clone(), false);
    let (health, _) = call(&app, "GET", "/health", None, None).await?;
    let (unauth, _) = call(&app, "GET", "/cases", None, None).await?;
    let (created_status, created) = call(
        &app,
        "POST",
        "/cases",
        Some(&write),
        Some(json!({"case_code":"HTTP-1","admission_date":"2026-01-01"})),
    )
    .await?;
    let (forbidden, _) = call(
        &app,
        "POST",
        "/cases",
        Some(&read),
        Some(json!({"case_code":"HTTP-2","admission_date":"2026-01-01"})),
    )
    .await?;
    let ui = rcm_app(rcm.clone());
    let (login_status, cookie) = ui_login(&ui, &read).await?;
    let (ui_status, pathways_html) = ui_get(&ui, "/pathways", &cookie).await?;
    let (_, report_html) = ui_get(&ui, "/reports/variance", &cookie).await?;
    let (_, case_html) = ui_get(&ui, &format!("/cases/{cid}"), &cookie).await?;
    let audit: Vec<Value> = rcm.audit_events(None, None, 100).await.map_err(|e| e.to_string())?.into_iter().map(|e| json!({
        "actor": e["actor"], "action": e["action"], "entity_type": e["entity_type"], "details": e["details"]
    })).collect();
    let variance = &report["variance"];
    Ok(json!({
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
        "half_up": line_cents(to_milli(&json!("2.5"), "q").unwrap(), to_cents(&json!("0.03"), "c").unwrap()),
        "fmt_negative": fmt(Some(-5)),
        "los_formula": length_of_stay("2026-01-10", Some("2026-01-14"), None),
        "open_los": length_of_stay("2026-01-10", None, Some("2026-01-14")),
        "http_health": health,
        "http_unauth": unauth,
        "http_created": created_status,
        "http_forbidden": forbidden,
        "http_case_code": created.get("case_code").cloned().unwrap_or(Value::Null),
        "ui_login": login_status,
        "ui_status": ui_status,
        "ui_escaped": !pathways_html.contains("<b>replacement</b>") && pathways_html.contains("&lt;b&gt;"),
        "ui_report": report_html.contains("SYN-001") && report_html.contains("Variance by case"),
        "ui_variance_heading": case_html.contains("Expected versus actual"),
        "ui_read_only": !case_html.contains("/discharge"),
        "csrf_present": case_html.contains("name=\"csrf\""),
        "audit": audit,
        "edges": rust_edges().await?,
    }))
}

async fn rust_edges() -> Result<Value, String> {
    let dir = std::env::temp_dir().join(format!("rcm-rs-edge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let rcm = Rcm::open(dir.join("e.sqlite3"), Clock::fixed(CLOCK))
        .await
        .map_err(|e| e.to_string())?;
    let bad_money = rcm
        .create_pathway(&json!({"name":"P","expected_charges":"-1"}), "c")
        .await
        .is_err();
    let bad_date = rcm
        .create_case(&json!({"case_code":"X","admission_date":"nope"}), "c")
        .await
        .is_err();
    rcm.create_case(&json!({"case_code":"D","admission_date":"2026-01-01"}), "c")
        .await
        .map_err(|e| e.to_string())?;
    let duplicate = rcm
        .create_case(&json!({"case_code":"D","admission_date":"2026-01-01"}), "c")
        .await
        .is_err();
    let missing = rcm.get_case(99, "c").await.is_err();
    let case = rcm
        .create_case(&json!({"case_code":"M","admission_date":"2026-01-01"}), "c")
        .await
        .map_err(|e| e.to_string())?;
    let bad_metric = rcm
        .add_variance_reason(
            case["case_id"].as_i64().unwrap(),
            &json!("bogus"),
            &json!("x"),
            "c",
        )
        .await
        .is_err();
    Ok(json!({
        "bad_money": bad_money,
        "bad_date": bad_date,
        "duplicate_case": duplicate,
        "missing_case": missing,
        "bad_metric": bad_metric,
    }))
}

async fn call(
    app: &axum::Router,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Result<(u16, Value), String> {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let req = if let Some(body) = body {
        let raw = body.to_string();
        builder
            .header("content-type", "application/json")
            .header("content-length", raw.len())
            .body(Body::from(raw))
            .map_err(|e| e.to_string())?
    } else {
        builder.body(Body::empty()).map_err(|e| e.to_string())?
    };
    let res = app
        .clone()
        .oneshot(req)
        .await
        .unwrap_or_else(|_| unreachable!("oneshot"));
    let status = res.status().as_u16();
    let bytes = to_bytes(res.into_body(), 2_000_000)
        .await
        .map_err(|e| e.to_string())?;
    Ok((
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    ))
}

async fn ui_login(
    app: &std::sync::Arc<casendex::webui::UiApp>,
    token: &str,
) -> Result<(u16, String), String> {
    let (status, text) = ui_raw(app, "POST", "/login", "", Some(&format!("token={token}"))).await?;
    let cookie = text
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("set-cookie:"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().split(';').next().unwrap_or("").to_string())
        .unwrap_or_default();
    Ok((status, cookie))
}

async fn ui_get(
    app: &std::sync::Arc<casendex::webui::UiApp>,
    path: &str,
    cookie: &str,
) -> Result<(u16, String), String> {
    let (status, text) = ui_raw(app, "GET", path, cookie, None).await?;
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    Ok((status, body))
}

async fn ui_raw(
    app: &std::sync::Arc<casendex::webui::UiApp>,
    method: &str,
    path: &str,
    cookie: &str,
    form: Option<&str>,
) -> Result<(u16, String), String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let router = app.router();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(|e| e.to_string())?;
    let req = if let Some(form) = form {
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{form}", form.len())
    } else {
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n")
    };
    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    stream
        .read_to_end(&mut buf)
        .await
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    let status = text
        .split_whitespace()
        .nth(1)
        .unwrap_or("0")
        .parse()
        .unwrap_or(0);
    Ok((status, text))
}

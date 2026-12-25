// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use std::collections::HashSet;
use std::sync::Arc;

use regex::Regex;
use serde_json::{json, Value};

use crate::error::AppError;
use crate::html::{self, Markup, Slot};
use crate::httpapi::{call_route, KindName};
use crate::store::{Principal, Rcm, CASE_STATUSES, VARIANCE_METRICS};
use crate::webui::{
    standard_sessions, AuthFn, Page, PageCtx, PageError, PageFn, PageOut, RevalFn, UiApp, UiUser,
};

const METRIC_LABELS: &[(&str, &str)] = &[
    ("los", "Length of stay"),
    ("charges", "Charges"),
    ("fixed_cost", "Fixed cost"),
    ("variable_cost", "Variable cost"),
    ("reimbursement", "Reimbursement"),
    ("resource", "Resource use"),
];

pub fn rcm_app(store: Rcm) -> Arc<UiApp> {
    let auth_store = store.clone();
    let authenticate: AuthFn = Arc::new(move |token| {
        let store = auth_store.clone();
        Box::pin(async move {
            match store.authenticate(&token).await.ok().flatten() {
                Some(p) => Some(UiUser {
                    actor: p.actor,
                    role: p.role,
                    token_id: Some(p.token_id),
                }),
                None => None,
            }
        })
    });
    let re_store = store.clone();
    let revalidate: RevalFn = Arc::new(move |user| {
        let store = re_store.clone();
        Box::pin(async move {
            let Some(id) = user.token_id else {
                return false;
            };
            store.token_active(id, &user.role).await.unwrap_or(false)
        })
    });
    let case = r"(?P<case_id>[0-9]{1,12})";
    let mut hosts = crate::webui::loopback_hosts();
    hosts.insert("127.0.0.1".into());
    Arc::new(UiApp {
        title: "Casendex".into(),
        banner: "Synthetic data only. Research and non-clinical use only.".into(),
        login_help:
            "Sign in with the API access token your operator created with 'casendex create-token'."
                .into(),
        nav: vec![
            ("/", "Overview", "read"),
            ("/cases", "Cases", "read"),
            ("/pathways", "Pathways", "read"),
            ("/reports/variance", "Variance report", "read"),
            ("/audit", "Audit trail", "admin"),
        ],
        pages: vec![
            mk("GET", r"^/$", "read", "home", page(store.clone(), home)),
            mk(
                "GET",
                r"^/pathways$",
                "read",
                "pathways",
                page(store.clone(), pathways),
            ),
            mk(
                "GET",
                r"^/pathways/new$",
                "write",
                "pathways.new",
                page(store.clone(), pathway_form),
            ),
            mk(
                "POST",
                r"^/pathways/new$",
                "write",
                "pathways.create",
                page(store.clone(), pathway_create),
            ),
            mk(
                "GET",
                r"^/pathways/(?P<pathway_id>[0-9]{1,12})$",
                "read",
                "pathways.view",
                page(store.clone(), pathway),
            ),
            mk(
                "GET",
                r"^/cases$",
                "read",
                "cases",
                page(store.clone(), cases),
            ),
            mk(
                "GET",
                r"^/cases/new$",
                "write",
                "cases.new",
                page(store.clone(), case_form),
            ),
            mk(
                "POST",
                r"^/cases/new$",
                "write",
                "cases.create",
                page(store.clone(), case_create),
            ),
            mk(
                "GET",
                &format!(r"^/cases/{case}$"),
                "read",
                "cases.view",
                page(store.clone(), case_page),
            ),
            mk(
                "POST",
                &format!(r"^/cases/{case}/resources$"),
                "write",
                "cases.resource",
                page(store.clone(), add_resource),
            ),
            mk(
                "POST",
                &format!(r"^/cases/{case}/variance-reasons$"),
                "write",
                "cases.reason",
                page(store.clone(), add_reason),
            ),
            mk(
                "POST",
                &format!(r"^/cases/{case}/notes$"),
                "write",
                "cases.note",
                page(store.clone(), add_note),
            ),
            mk(
                "POST",
                &format!(r"^/cases/{case}/discharge$"),
                "write",
                "cases.discharge",
                page(store.clone(), discharge),
            ),
            mk(
                "GET",
                r"^/reports/variance$",
                "read",
                "reports.variance",
                page(store.clone(), variance_report),
            ),
            mk("GET", r"^/audit$", "admin", "audit", page(store, audit)),
        ],
        stylesheet: String::new(),
        allowed_hosts: std::sync::Mutex::new(hosts),
        sessions: standard_sessions(),
        limiter: crate::webui::RateLimiter::new(
            crate::webui::LOGIN_ATTEMPTS_PER_MINUTE,
            Arc::new(default_clock()),
        ),
        tls: std::sync::atomic::AtomicBool::new(false),
        authenticate,
        revalidate,
    })
}

fn default_clock() -> impl Fn() -> f64 + Send + Sync {
    let start = std::time::Instant::now();
    move || start.elapsed().as_secs_f64()
}

fn page<F, Fut>(store: Rcm, f: F) -> PageFn
where
    F: Fn(Rcm, PageCtx) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = Result<PageOut, PageError>> + Send + 'static,
{
    Arc::new(move |ctx| {
        let store = store.clone();
        Box::pin(f(store, ctx))
    })
}

fn mk(
    method: &'static str,
    pattern: &str,
    role: &'static str,
    name: &'static str,
    func: PageFn,
) -> Page {
    Page {
        method,
        pattern: Regex::new(pattern).expect("page"),
        role,
        name,
        func,
    }
}

fn map_err(err: AppError) -> PageError {
    match err {
        AppError::BadRequest(m) | AppError::Msg(m) => PageError::BadRequest(m),
        AppError::NotFound(_) => PageError::NotFound,
        AppError::Forbidden(_) => PageError::Forbidden,
        AppError::Conflict => PageError::Conflict,
        _ => PageError::Internal,
    }
}

fn principal(ctx: &PageCtx) -> Principal {
    Principal {
        actor: ctx.user.actor.clone(),
        role: ctx.user.role.clone(),
        token_id: ctx.user.token_id.unwrap_or(0),
    }
}

async fn api(
    store: &Rcm,
    ctx: &PageCtx,
    kind: KindName,
    params: &[(&str, String)],
    query: &[(&str, String)],
    body: Value,
) -> Result<Value, PageError> {
    let mut p = std::collections::HashMap::new();
    for (k, v) in params {
        p.insert((*k).to_string(), v.clone());
    }
    let mut q = std::collections::HashMap::new();
    for (k, v) in query {
        q.insert((*k).to_string(), v.clone());
    }
    call_route(store, &principal(ctx), kind, &p, &q, &body)
        .await
        .map(|(_, v)| v)
        .map_err(map_err)
}

fn money(value: &Value) -> String {
    match value {
        Value::Null => "-".into(),
        Value::String(s) if s.is_empty() => "-".into(),
        other => format!("${}", text(other)),
    }
}

fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn signed(value: &Value) -> Markup {
    if value.is_null() || value.as_str() == Some("") {
        return Markup::new("-");
    }
    let raw = text(value);
    let negative = raw.starts_with('-');
    let zero = raw
        .trim_matches(|c| c == '-' || c == '0' || c == '.')
        .is_empty();
    let css = if negative || zero { "ok" } else { "bad" };
    let shown = if negative { raw } else { format!("+{raw}") };
    html::render(
        "<span class=\"pill {css}\">{v}</span>",
        &[("css", Slot::Text(css.into())), ("v", Slot::Text(shown))],
    )
    .unwrap_or(Markup::empty())
}

async fn home(store: Rcm, ctx: PageCtx) -> Result<PageOut, PageError> {
    let cases = api(
        &store,
        &ctx,
        KindName::ListCases,
        &[],
        &[("limit", "1000".into())],
        json!({}),
    )
    .await?;
    let pathways = api(&store, &ctx, KindName::ListPathways, &[], &[], json!({})).await?;
    let list = cases.as_array().cloned().unwrap_or_default();
    let count = |status: &str| list.iter().filter(|c| c["status"] == status).count();
    let stats = html::join(&[
        stat(count("open"), "Open cases", html::link("/cases", "View", &[("status", "open".into())]).unwrap_or(Markup::empty())),
        stat(count("discharged"), "Discharged", html::link("/cases", "View", &[("status", "discharged".into())]).unwrap_or(Markup::empty())),
        stat(pathways.as_array().map(|a| a.len()).unwrap_or(0), "Active pathways", html::link("/pathways", "View", &[]).unwrap_or(Markup::empty())),
        html::render(
            "<div class=\"stat\"><span class=\"value\">&#8599;</span><span class=\"label\">Variance report</span> {go}</div>",
            &[("go", Slot::Html(html::link("/reports/variance", "Open", &[]).unwrap_or(Markup::empty())))],
        ).unwrap_or(Markup::empty()),
    ]);
    let body = html::render(
        "<p>Plan care with pathways (expected days, resources and costs), track cases against them, record actual resources, and review expected-versus-actual variance with documented reasons.</p><div class=\"stats\">{s}</div>",
        &[("s", Slot::Html(stats))],
    ).map_err(PageError::BadRequest)?;
    Ok(PageOut::Html("Resource case management".into(), body))
}

fn stat(n: usize, label: &str, go: Markup) -> Markup {
    html::render(
        "<div class=\"stat\"><span class=\"value\">{n}</span><span class=\"label\">{label}</span> {go}</div>",
        &[
            ("n", Slot::Text(n.to_string())),
            ("label", Slot::Text(label.into())),
            ("go", Slot::Html(go)),
        ],
    )
    .unwrap_or(Markup::empty())
}

async fn pathways(store: Rcm, ctx: PageCtx) -> Result<PageOut, PageError> {
    let rows = api(&store, &ctx, KindName::ListPathways, &[], &[], json!({})).await?;
    let list = rows.as_array().cloned().unwrap_or_default();
    let add = if ctx.user.has("write") {
        html::link("/pathways/new", "New pathway", &[]).unwrap_or(Markup::empty())
    } else {
        Markup::empty()
    };
    let table_rows: Vec<Vec<Slot>> = list
        .iter()
        .map(|p| {
            vec![
                Slot::Html(
                    html::link(
                        &format!("/pathways/{}", p["pathway_id"]),
                        &text(&p["name"]),
                        &[],
                    )
                    .unwrap_or(Markup::empty()),
                ),
                Slot::Text(text(&p["expected_los"])),
                Slot::Text(money(&p["expected_charges"])),
                Slot::Text(money(&p["expected_fixed_cost"])),
                Slot::Text(money(&p["expected_variable_cost"])),
                Slot::Text(money(&p["expected_reimbursement"])),
            ]
        })
        .collect();
    let table = html::table(
        &[
            "Pathway",
            "Expected LOS (days)",
            "Expected charges",
            "Expected fixed",
            "Expected variable",
            "Expected reimbursement",
        ],
        &table_rows,
        &format!("Active pathways ({})", list.len()),
    );
    let body = html::render(
        "<p>{add}</p>{t}",
        &[("add", Slot::Html(add)), ("t", Slot::Html(table))],
    )
    .map_err(PageError::BadRequest)?;
    Ok(PageOut::Html("Pathways".into(), body))
}

async fn pathway(store: Rcm, ctx: PageCtx) -> Result<PageOut, PageError> {
    let id = ctx.params.get("pathway_id").cloned().unwrap_or_default();
    let p = api(
        &store,
        &ctx,
        KindName::GetPathway,
        &[("pathway_id", id)],
        &[],
        json!({}),
    )
    .await?;
    let summary = html::definition_list(&[
        ("Description", text(&p["description"])),
        (
            "Expected length of stay",
            format!("{} days", text(&p["expected_los"])),
        ),
        ("Expected charges", money(&p["expected_charges"])),
        ("Expected fixed cost", money(&p["expected_fixed_cost"])),
        (
            "Expected variable cost",
            money(&p["expected_variable_cost"]),
        ),
        (
            "Expected reimbursement",
            money(&p["expected_reimbursement"]),
        ),
    ]);
    let items = p["items"].as_array().cloned().unwrap_or_default();
    let rows: Vec<Vec<Slot>> = items
        .iter()
        .map(|i| {
            vec![
                Slot::Text(text(&i["day"])),
                Slot::Text(text(&i["department"])),
                Slot::Text(text(&i["category"])),
                Slot::Text(text(&i["item"])),
                Slot::Text(text(&i["quantity"])),
                Slot::Text(money(&i["unit_cost"])),
                Slot::Text(text(&i["cost_type"])),
            ]
        })
        .collect();
    let table = html::table(
        &[
            "Day",
            "Department",
            "Category",
            "Resource",
            "Quantity",
            "Unit cost",
            "Cost type",
        ],
        &rows,
        "Planned resources",
    );
    Ok(PageOut::Html(
        format!("Pathway: {}", text(&p["name"])),
        html::join(&[summary, table]),
    ))
}

async fn pathway_form(_store: Rcm, ctx: PageCtx) -> Result<PageOut, PageError> {
    let inner = html::join(&[
        html::text_input("name", "Pathway name", "text", true, 120),
        html::textarea("description", "Description", false, 2000),
        html::text_input_value("expected_los", "Expected length of stay (days)", "0", "number", false, 4),
        html::text_input_value("expected_charges", "Expected charges ($)", "0", "text", false, 16),
        html::text_input_value("expected_fixed_cost", "Expected fixed cost ($)", "0", "text", false, 16),
        html::text_input_value("expected_variable_cost", "Expected variable cost ($)", "0", "text", false, 16),
        html::text_input_value("expected_reimbursement", "Expected reimbursement ($)", "0", "text", false, 16),
        html::textarea("items", "Planned resources: one per line as day | department | category | resource | quantity | unit cost | variable, fixed or charge", false, 20000),
    ]);
    let form = html::post_form(
        "/pathways/new",
        &ctx.csrf,
        &inner,
        "Create pathway",
        "",
        false,
    );
    Ok(PageOut::Html(
        "New pathway".into(),
        html::render("<div class=\"card\">{f}</div>", &[("f", Slot::Html(form))])
            .map_err(PageError::BadRequest)?,
    ))
}

fn parse_items(text: &str) -> Result<Vec<Value>, PageError> {
    let mut items = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('|').map(str::trim).collect();
        if parts.len() != 7 {
            return Err(PageError::BadRequest(format!(
                "resource line {} must have 7 parts separated by |",
                idx + 1
            )));
        }
        items.push(json!({
            "day": if parts[0].is_empty() { "0" } else { parts[0] },
            "department": parts[1],
            "category": parts[2],
            "item": parts[3],
            "quantity": if parts[4].is_empty() { "1" } else { parts[4] },
            "unit_cost": if parts[5].is_empty() { "0" } else { parts[5] },
            "cost_type": if parts[6].is_empty() { "variable" } else { parts[6] },
        }));
    }
    Ok(items)
}

async fn pathway_create(store: Rcm, ctx: PageCtx) -> Result<PageOut, PageError> {
    let f = &ctx.form;
    let body = json!({
        "name": f.get("name").cloned().unwrap_or_default(),
        "description": f.get("description").cloned().unwrap_or_default(),
        "expected_los": f.get("expected_los").filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| "0".into()),
        "expected_charges": f.get("expected_charges").filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| "0".into()),
        "expected_fixed_cost": f.get("expected_fixed_cost").filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| "0".into()),
        "expected_variable_cost": f.get("expected_variable_cost").filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| "0".into()),
        "expected_reimbursement": f.get("expected_reimbursement").filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| "0".into()),
        "items": parse_items(f.get("items").map(String::as_str).unwrap_or(""))?,
    });
    let created = api(&store, &ctx, KindName::CreatePathway, &[], &[], body).await?;
    ctx.flash(&format!("Pathway '{}' created.", text(&created["name"])));
    Ok(PageOut::Redirect(format!(
        "/pathways/{}",
        created["pathway_id"]
    )))
}

async fn cases(store: Rcm, ctx: PageCtx) -> Result<PageOut, PageError> {
    let status = ctx.query.get("status").cloned().unwrap_or_default();
    let manager: String = ctx
        .query
        .get("case_manager")
        .cloned()
        .unwrap_or_default()
        .chars()
        .take(64)
        .collect();
    if !status.is_empty() && !CASE_STATUSES.contains(&status.as_str()) {
        return Err(PageError::Ui(400, "Unknown case status.".into()));
    }
    let rows = api(
        &store,
        &ctx,
        KindName::ListCases,
        &[],
        &[
            ("status", status.clone()),
            ("case_manager", manager.clone()),
            ("limit", "200".into()),
        ],
        json!({}),
    )
    .await?;
    let list = rows.as_array().cloned().unwrap_or_default();
    let mut options = vec![("", "Any")];
    let mut statuses: Vec<&str> = CASE_STATUSES.to_vec();
    statuses.sort();
    for s in statuses {
        options.push((s, s));
    }
    let filt = html::get_form(
        "/cases",
        &html::join(&[
            html::select("status", "Status", &options, &status),
            html::text_input_value("case_manager", "Case manager", &manager, "text", false, 64),
        ]),
        "Filter",
    );
    let add = if ctx.user.has("write") {
        html::link("/cases/new", "New case", &[]).unwrap_or(Markup::empty())
    } else {
        Markup::empty()
    };
    let table_rows: Vec<Vec<Slot>> = list
        .iter()
        .map(|c| {
            vec![
                Slot::Html(
                    html::link(
                        &format!("/cases/{}", c["case_id"]),
                        &text(&c["case_code"]),
                        &[],
                    )
                    .unwrap_or(Markup::empty()),
                ),
                Slot::Text(
                    format!("{} {}", text(&c["first_name"]), text(&c["last_name"]))
                        .trim()
                        .to_string(),
                ),
                Slot::Text(text(&c["admission_date"])),
                Slot::Text(text(&c["discharge_date"])),
                Slot::Text(text(&c["pathway_id"])),
                Slot::Text(text(&c["case_manager"])),
                Slot::Text(text(&c["status"])),
            ]
        })
        .collect();
    let table = html::table(
        &[
            "Case",
            "Patient",
            "Admitted",
            "Discharged",
            "Pathway",
            "Case manager",
            "Status",
        ],
        &table_rows,
        &format!("Cases ({})", list.len()),
    );
    let body = html::render(
        "<div class=\"toolbar\">{f}</div><p>{add}</p>{t}",
        &[
            ("f", Slot::Html(filt)),
            ("add", Slot::Html(add)),
            ("t", Slot::Html(table)),
        ],
    )
    .map_err(PageError::BadRequest)?;
    Ok(PageOut::Html("Cases".into(), body))
}

async fn case_form(store: Rcm, ctx: PageCtx) -> Result<PageOut, PageError> {
    let pathways = api(&store, &ctx, KindName::ListPathways, &[], &[], json!({})).await?;
    let list = pathways.as_array().cloned().unwrap_or_default();
    let mut owned: Vec<(String, String)> = vec![("".into(), "None".into())];
    for p in &list {
        owned.push((text(&p["pathway_id"]), text(&p["name"])));
    }
    let refs: Vec<(&str, &str)> = owned
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let inner = html::join(&[
        html::text_input("case_code", "Case code", "text", true, 64),
        html::text_input(
            "patient_code",
            "Patient code (synthetic)",
            "text",
            false,
            64,
        ),
        html::text_input("first_name", "First name", "text", false, 80),
        html::text_input("last_name", "Last name", "text", false, 80),
        html::text_input("admission_date", "Admission date", "date", true, 10),
        html::text_input_value(
            "case_manager",
            "Case manager",
            &ctx.user.actor,
            "text",
            false,
            64,
        ),
        html::text_input("drg", "DRG", "number", false, 4),
        html::text_input("payor_code", "Payor code", "text", false, 32),
        html::select("pathway_id", "Pathway (sets expected values)", &refs, ""),
        html::text_input("chief_complaint", "Chief complaint", "text", false, 500),
        html::text_input("location", "Location", "text", false, 80),
    ]);
    let form = html::post_form("/cases/new", &ctx.csrf, &inner, "Create case", "", false);
    Ok(PageOut::Html(
        "New case".into(),
        html::render("<div class=\"card\">{f}</div>", &[("f", Slot::Html(form))])
            .map_err(PageError::BadRequest)?,
    ))
}

async fn case_create(store: Rcm, ctx: PageCtx) -> Result<PageOut, PageError> {
    let mut body = serde_json::Map::new();
    for key in [
        "case_code",
        "patient_code",
        "first_name",
        "last_name",
        "admission_date",
        "case_manager",
        "drg",
        "payor_code",
        "pathway_id",
        "chief_complaint",
        "location",
    ] {
        let value = ctx.form.get(key).cloned().unwrap_or_default();
        if !value.is_empty() || key == "case_code" || key == "admission_date" {
            body.insert(key.into(), json!(value));
        }
    }
    let created = api(
        &store,
        &ctx,
        KindName::CreateCase,
        &[],
        &[],
        Value::Object(body),
    )
    .await?;
    ctx.flash(&format!("Case {} created.", text(&created["case_code"])));
    Ok(PageOut::Redirect(format!("/cases/{}", created["case_id"])))
}

async fn case_page(store: Rcm, ctx: PageCtx) -> Result<PageOut, PageError> {
    let id = ctx.params.get("case_id").cloned().unwrap_or_default();
    let as_of = ctx.query.get("as_of").cloned().unwrap_or_default();
    let report = api(
        &store,
        &ctx,
        KindName::Variance,
        &[("case_id", id.clone())],
        &[("as_of", as_of.clone())],
        json!({}),
    )
    .await?;
    let c = &report["case"];
    let v = &report["variance"];
    let patient = format!(
        "{} {}{}",
        text(&c["first_name"]),
        text(&c["last_name"]),
        if text(&c["patient_code"]).is_empty() {
            String::new()
        } else {
            format!(" ({})", text(&c["patient_code"]))
        }
    );
    let summary = html::definition_list(&[
        ("Patient", patient.trim().to_string()),
        ("Status", text(&c["status"])),
        ("Admitted", text(&c["admission_date"])),
        (
            "Discharged",
            if c["discharge_date"].is_null() {
                "not yet".into()
            } else {
                text(&c["discharge_date"])
            },
        ),
        (
            "Pathway",
            if c["pathway_id"].is_null() {
                "none".into()
            } else {
                format!("Pathway #{}", text(&c["pathway_id"]))
            },
        ),
        (
            "DRG / payor",
            format!(
                "{} / {}",
                if c["drg"].is_null() {
                    "-".into()
                } else {
                    text(&c["drg"])
                },
                if text(&c["payor_code"]).is_empty() {
                    "-".into()
                } else {
                    text(&c["payor_code"])
                }
            ),
        ),
        ("Case manager", text(&c["case_manager"])),
        ("Chief complaint", text(&c["chief_complaint"])),
        ("Location", text(&c["location"])),
    ]);
    let variance = variance_table(v);
    let items = v["actual_items"].as_array().cloned().unwrap_or_default();
    let actual_rows: Vec<Vec<Slot>> = items
        .iter()
        .map(|i| {
            vec![
                Slot::Text(text(&i["day"])),
                Slot::Text(text(&i["service_date"])),
                Slot::Text(text(&i["department"])),
                Slot::Text(text(&i["category"])),
                Slot::Text(text(&i["item"])),
                Slot::Text(text(&i["quantity"])),
                Slot::Text(money(&i["unit_cost"])),
                Slot::Text(money(&i["amount"])),
                Slot::Text(text(&i["cost_type"])),
                Slot::Text(text(&i["recorded_by"])),
            ]
        })
        .collect();
    let actual = html::table(
        &[
            "Day",
            "Service date",
            "Department",
            "Category",
            "Resource",
            "Quantity",
            "Unit cost",
            "Amount",
            "Type",
            "Recorded by",
        ],
        &actual_rows,
        "Actual resources",
    );
    let reasons = v["variance_reasons"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let reason_rows: Vec<Vec<Slot>> = reasons
        .iter()
        .map(|r| {
            let metric = text(&r["metric"]);
            let label = METRIC_LABELS
                .iter()
                .find(|(k, _)| *k == metric)
                .map(|(_, l)| *l)
                .unwrap_or(metric.as_str());
            vec![
                Slot::Text(html::when(r["created_at"].as_str())),
                Slot::Text(label.into()),
                Slot::Text(text(&r["reason"])),
                Slot::Text(text(&r["author"])),
            ]
        })
        .collect();
    let reason_table = html::table(
        &["When (UTC)", "Metric", "Reason", "By"],
        &reason_rows,
        "Documented variance reasons",
    );
    let notes = v["notes"].as_array().cloned().unwrap_or_default();
    let note_rows: Vec<Vec<Slot>> = notes
        .iter()
        .map(|n| {
            vec![
                Slot::Text(html::when(n["created_at"].as_str())),
                Slot::Text(text(&n["author"])),
                Slot::Text(text(&n["note"])),
            ]
        })
        .collect();
    let note_table = html::table(&["When (UTC)", "Author", "Note"], &note_rows, "Case notes");
    let asof = html::get_form(
        &format!("/cases/{id}"),
        &html::text_input_value(
            "as_of",
            "Length of stay as of (open cases)",
            &as_of,
            "date",
            false,
            10,
        ),
        "Recalculate",
    );
    let mut parts = vec![
        summary,
        html::render(
            "<h2>Expected versus actual</h2><div class=\"toolbar\">{f}</div>{t}",
            &[("f", Slot::Html(asof)), ("t", Slot::Html(variance))],
        )
        .map_err(PageError::BadRequest)?,
        actual,
        reason_table,
        note_table,
    ];
    if ctx.user.has("write") {
        parts.push(case_actions(&ctx, &id, c)?);
    }
    Ok(PageOut::Html(
        format!("Case {}", text(&c["case_code"])),
        html::join(&parts),
    ))
}

fn variance_table(v: &Value) -> Markup {
    let los = &v["los"];
    let mut rows = vec![vec![
        Slot::Text("Length of stay (days)".into()),
        Slot::Text(text(&los["expected"])),
        Slot::Text(text(&los["actual"])),
        Slot::Html(signed(&los["variance"])),
        Slot::Text(if los["basis"] == "discharge" {
            "discharge date".into()
        } else {
            "as-of date".into()
        }),
    ]];
    for key in ["charges", "fixed_cost", "variable_cost", "reimbursement"] {
        let m = &v[key];
        let label = METRIC_LABELS
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, l)| *l)
            .unwrap_or(key);
        rows.push(vec![
            Slot::Text(label.into()),
            Slot::Text(money(&m["expected"])),
            Slot::Text(money(&m["actual"])),
            Slot::Html(signed(&m["variance"])),
            Slot::Text(if m["actual"].is_null() {
                "not tracked".into()
            } else {
                "recorded resources".into()
            }),
        ]);
    }
    html::table(
        &["Metric", "Expected", "Actual", "Variance", "Basis"],
        &rows,
        "Variance (positive = over plan)",
    )
}

fn case_actions(ctx: &PageCtx, case_id: &str, c: &Value) -> Result<Markup, PageError> {
    let resource = html::post_form(
        &format!("/cases/{case_id}/resources"),
        &ctx.csrf,
        &html::join(&[
            html::text_input("item", "Resource", "text", true, 200),
            html::text_input("department", "Department", "text", false, 80),
            html::text_input("category", "Category", "text", false, 80),
            html::text_input_value("day", "Day of stay", "0", "number", false, 4),
            html::text_input("service_date", "Service date", "date", false, 10),
            html::text_input_value("quantity", "Quantity", "1", "text", false, 16),
            html::text_input_value("unit_cost", "Unit cost ($)", "0", "text", false, 16),
            html::select(
                "cost_type",
                "Cost type",
                &[
                    ("variable", "Variable cost"),
                    ("fixed", "Fixed cost"),
                    ("charge", "Charge"),
                ],
                "variable",
            ),
        ]),
        "Record resource",
        "",
        false,
    );
    let mut metrics: Vec<&str> = VARIANCE_METRICS.to_vec();
    metrics.sort();
    let metric_opts: Vec<(&str, &str)> = metrics
        .iter()
        .map(|m| {
            let label = METRIC_LABELS
                .iter()
                .find(|(k, _)| k == m)
                .map(|(_, l)| *l)
                .unwrap_or(*m);
            (*m, label)
        })
        .collect();
    let reason = html::post_form(
        &format!("/cases/{case_id}/variance-reasons"),
        &ctx.csrf,
        &html::join(&[
            html::select("metric", "Metric", &metric_opts, "charges"),
            html::textarea("reason", "Reason for the variance", true, 2000),
        ]),
        "Add reason",
        "",
        false,
    );
    let note = html::post_form(
        &format!("/cases/{case_id}/notes"),
        &ctx.csrf,
        &html::textarea("note", "Note", true, 8000),
        "Add note",
        "secondary",
        false,
    );
    let mut out = vec![html::render(
        "<h2>Update this case</h2><div class=\"grid2\"><fieldset><legend>Record an actual resource</legend>{r}</fieldset><fieldset><legend>Explain a variance</legend>{v}</fieldset></div><fieldset><legend>Case note</legend>{n}</fieldset>",
        &[("r", Slot::Html(resource)), ("v", Slot::Html(reason)), ("n", Slot::Html(note))],
    ).map_err(PageError::BadRequest)?];
    if c["status"] == "open" {
        let form = html::post_form(
            &format!("/cases/{case_id}/discharge"),
            &ctx.csrf,
            &html::text_input("discharge_date", "Discharge date", "date", true, 10),
            "Discharge case",
            "danger",
            true,
        );
        out.push(
            html::render(
                "<fieldset><legend>Discharge</legend>{f}</fieldset>",
                &[("f", Slot::Html(form))],
            )
            .map_err(PageError::BadRequest)?,
        );
    }
    Ok(html::join(&out))
}

async fn add_resource(store: Rcm, ctx: PageCtx) -> Result<PageOut, PageError> {
    let id = ctx.params.get("case_id").cloned().unwrap_or_default();
    let mut body = serde_json::Map::new();
    for key in [
        "item",
        "department",
        "category",
        "service_date",
        "cost_type",
    ] {
        body.insert(
            key.into(),
            json!(ctx.form.get(key).cloned().unwrap_or_default()),
        );
    }
    body.insert(
        "day".into(),
        json!(ctx
            .form
            .get("day")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| "0".into())),
    );
    body.insert(
        "quantity".into(),
        json!(ctx
            .form
            .get("quantity")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| "1".into())),
    );
    body.insert(
        "unit_cost".into(),
        json!(ctx
            .form
            .get("unit_cost")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| "0".into())),
    );
    if body.get("service_date").and_then(|v| v.as_str()) == Some("") {
        body.remove("service_date");
    }
    api(
        &store,
        &ctx,
        KindName::AddActual,
        &[("case_id", id.clone())],
        &[],
        Value::Object(body),
    )
    .await?;
    ctx.flash("Resource recorded.");
    Ok(PageOut::Redirect(format!("/cases/{id}")))
}

async fn add_reason(store: Rcm, ctx: PageCtx) -> Result<PageOut, PageError> {
    let id = ctx.params.get("case_id").cloned().unwrap_or_default();
    api(
        &store,
        &ctx,
        KindName::AddReason,
        &[("case_id", id.clone())],
        &[],
        json!({"metric": ctx.form.get("metric"), "reason": ctx.form.get("reason")}),
    )
    .await?;
    ctx.flash("Variance reason recorded.");
    Ok(PageOut::Redirect(format!("/cases/{id}")))
}

async fn add_note(store: Rcm, ctx: PageCtx) -> Result<PageOut, PageError> {
    let id = ctx.params.get("case_id").cloned().unwrap_or_default();
    api(
        &store,
        &ctx,
        KindName::AddNote,
        &[("case_id", id.clone())],
        &[],
        json!({"note": ctx.form.get("note")}),
    )
    .await?;
    ctx.flash("Note added.");
    Ok(PageOut::Redirect(format!("/cases/{id}")))
}

async fn discharge(store: Rcm, ctx: PageCtx) -> Result<PageOut, PageError> {
    let id = ctx.params.get("case_id").cloned().unwrap_or_default();
    let note = crate::webui::require_confirmation(&ctx.form)?;
    api(
        &store,
        &ctx,
        KindName::Discharge,
        &[("case_id", id.clone())],
        &[],
        json!({"discharge_date": ctx.form.get("discharge_date")}),
    )
    .await?;
    api(
        &store,
        &ctx,
        KindName::AddNote,
        &[("case_id", id.clone())],
        &[],
        json!({"note": format!("Discharge: {note}")}),
    )
    .await?;
    ctx.flash("Case discharged.");
    Ok(PageOut::Redirect(format!("/cases/{id}")))
}

async fn variance_report(store: Rcm, ctx: PageCtx) -> Result<PageOut, PageError> {
    let status = ctx.query.get("status").cloned().unwrap_or_default();
    let manager: String = ctx
        .query
        .get("case_manager")
        .cloned()
        .unwrap_or_default()
        .chars()
        .take(64)
        .collect();
    if !status.is_empty() && !CASE_STATUSES.contains(&status.as_str()) {
        return Err(PageError::Ui(400, "Unknown case status.".into()));
    }
    let cases = api(
        &store,
        &ctx,
        KindName::ListCases,
        &[],
        &[
            ("status", status.clone()),
            ("case_manager", manager.clone()),
            ("limit", "100".into()),
        ],
        json!({}),
    )
    .await?;
    let list = cases.as_array().cloned().unwrap_or_default();
    let mut rows = Vec::new();
    for c in &list {
        let report = api(
            &store,
            &ctx,
            KindName::Variance,
            &[("case_id", text(&c["case_id"]))],
            &[],
            json!({}),
        )
        .await?;
        let v = &report["variance"];
        rows.push(vec![
            Slot::Html(
                html::link(
                    &format!("/cases/{}", c["case_id"]),
                    &text(&c["case_code"]),
                    &[],
                )
                .unwrap_or(Markup::empty()),
            ),
            Slot::Text(text(&c["status"])),
            Slot::Text(text(&c["case_manager"])),
            Slot::Text(format!(
                "{} / {}",
                text(&v["los"]["expected"]),
                text(&v["los"]["actual"])
            )),
            Slot::Html(signed(&v["los"]["variance"])),
            Slot::Html(signed(&v["charges"]["variance"])),
            Slot::Html(signed(&v["fixed_cost"]["variance"])),
            Slot::Html(signed(&v["variable_cost"]["variance"])),
            Slot::Text(
                v["variance_reasons"]
                    .as_array()
                    .map(|a| a.len())
                    .unwrap_or(0)
                    .to_string(),
            ),
        ]);
    }
    let mut options = vec![("", "Any")];
    let mut statuses: Vec<&str> = CASE_STATUSES.to_vec();
    statuses.sort();
    for s in statuses {
        options.push((s, s));
    }
    let filt = html::get_form(
        "/reports/variance",
        &html::join(&[
            html::select("status", "Status", &options, &status),
            html::text_input_value("case_manager", "Case manager", &manager, "text", false, 64),
        ]),
        "Run report",
    );
    let table = html::table(
        &[
            "Case",
            "Status",
            "Case manager",
            "LOS exp / act",
            "LOS var",
            "Charges var",
            "Fixed var",
            "Variable var",
            "Reasons",
        ],
        &rows,
        &format!("Variance by case ({})", list.len()),
    );
    let body = html::render(
        "<div class=\"toolbar\">{f}</div>{t}<p class=\"muted\">Up to {n} most recent cases. Positive variance (red) is over plan; open-case length of stay is counted to today.</p>",
        &[("f", Slot::Html(filt)), ("t", Slot::Html(table)), ("n", Slot::Text("100".into()))],
    ).map_err(PageError::BadRequest)?;
    Ok(PageOut::Html(
        "Expected versus actual variance".into(),
        body,
    ))
}

async fn audit(store: Rcm, ctx: PageCtx) -> Result<PageOut, PageError> {
    let events = api(
        &store,
        &ctx,
        KindName::Audit,
        &[],
        &[("limit", "200".into())],
        json!({}),
    )
    .await?;
    let list = events.as_array().cloned().unwrap_or_default();
    let rows: Vec<Vec<Slot>> = list
        .iter()
        .map(|e| {
            let details = e["details"]
                .as_object()
                .map(|m| {
                    let mut keys: Vec<_> = m.keys().cloned().collect();
                    keys.sort();
                    keys.iter()
                        .map(|k| format!("{k}={}", m[k]))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            vec![
                Slot::Text(text(&e["created_at"])),
                Slot::Text(text(&e["actor"])),
                Slot::Text(text(&e["action"])),
                Slot::Text(
                    format!("{} {}", text(&e["entity_type"]), text(&e["entity_id"]))
                        .trim()
                        .to_string(),
                ),
                Slot::Text(details),
            ]
        })
        .collect();
    Ok(PageOut::Html(
        "Audit trail".into(),
        html::table(
            &["When (UTC)", "Actor", "Action", "Entity", "Details"],
            &rows,
            "Most recent 200 events",
        ),
    ))
}

#[allow(dead_code)]
fn _keep(hosts: HashSet<String>) -> usize {
    hosts.len()
}

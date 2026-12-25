// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, Method, Request, Response, StatusCode};
use axum::middleware::{self, Next};
use axum::Router;
use regex::Regex;
use serde_json::{json, Value};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::set_header::SetResponseHeaderLayer;

use crate::error::AppError;
use crate::store::{Principal, Rcm};
use crate::util::{self, parse_int};

pub const MAX_BODY_BYTES: usize = 1_048_576;

static ACCESS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn access_log() -> Vec<String> {
    ACCESS.lock().expect("log").clone()
}

pub fn clear_access_log() {
    ACCESS.lock().expect("log").clear();
}

struct ApiState {
    store: Rcm,
    tls: bool,
}

#[derive(Clone, Copy)]
enum Kind {
    ListPathways,
    CreatePathway,
    GetPathway,
    ListCases,
    CreateCase,
    GetCase,
    Discharge,
    AddActual,
    AddNote,
    AddReason,
    Variance,
    Audit,
}

struct RouteDef {
    method: &'static str,
    pattern: Regex,
    role: &'static str,
    kind: Kind,
}

pub fn router(store: Rcm, tls: bool) -> Router {
    let state = Arc::new(ApiState { store, tls });
    Router::new()
        .fallback(dispatch)
        .with_state(state)
        .layer(middleware::from_fn(length_guard))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(RequestBodyLimitLayer::new(MAX_BODY_BYTES))
}

async fn length_guard(req: Request<Body>, next: Next) -> Response<Body> {
    if let Some(len) = content_len(req.headers()) {
        if len > MAX_BODY_BYTES as i64 {
            return json_response(
                413,
                &json!({"error": "request body too large"}),
                false,
                None,
            );
        }
    }
    next.run(req).await
}

fn routes() -> Vec<RouteDef> {
    let case = r"(?P<case_id>[0-9]{1,12})";
    vec![
        route("GET", r"^/pathways$", "read", Kind::ListPathways),
        route("POST", r"^/pathways$", "write", Kind::CreatePathway),
        route(
            "GET",
            r"^/pathways/(?P<pathway_id>[0-9]{1,12})$",
            "read",
            Kind::GetPathway,
        ),
        route("GET", r"^/cases$", "read", Kind::ListCases),
        route("POST", r"^/cases$", "write", Kind::CreateCase),
        route("GET", &format!(r"^/cases/{case}$"), "read", Kind::GetCase),
        route(
            "POST",
            &format!(r"^/cases/{case}/discharge$"),
            "write",
            Kind::Discharge,
        ),
        route(
            "POST",
            &format!(r"^/cases/{case}/actual-items$"),
            "write",
            Kind::AddActual,
        ),
        route(
            "POST",
            &format!(r"^/cases/{case}/notes$"),
            "write",
            Kind::AddNote,
        ),
        route(
            "POST",
            &format!(r"^/cases/{case}/variance-reasons$"),
            "write",
            Kind::AddReason,
        ),
        route(
            "GET",
            &format!(r"^/cases/{case}/variance$"),
            "read",
            Kind::Variance,
        ),
        route("GET", r"^/audit$", "admin", Kind::Audit),
    ]
}

fn route(method: &'static str, pattern: &str, role: &'static str, kind: Kind) -> RouteDef {
    RouteDef {
        method,
        pattern: Regex::new(pattern).expect("route"),
        role,
        kind,
    }
}

async fn dispatch(State(state): State<Arc<ApiState>>, req: Request<Body>) -> Response<Body> {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let response = match drive(&state, req).await {
        Ok(resp) => resp,
        Err(err) => {
            let (status, body) = map_err(err);
            json_response(status, &body, state.tls, None)
        }
    };
    let status = response.status().as_u16();
    ACCESS
        .lock()
        .expect("log")
        .push(format!("{method} {path} {status}"));
    response
}

async fn drive(state: &ApiState, req: Request<Body>) -> Result<Response<Body>, AppError> {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let query = query_map(req.uri().query().unwrap_or(""))?;
    let (parts, body) = if matches!(method, Method::GET | Method::POST) {
        read_body(req).await?
    } else {
        let (parts, _) = req.into_parts();
        (parts, json!({}))
    };
    finish(state, &method, &path, &parts.headers, &query, &body).await
}

fn bearer_from(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let rest = value.strip_prefix("Bearer ")?;
    let token = rest.trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

async fn read_body(req: Request<Body>) -> Result<(axum::http::request::Parts, Value), AppError> {
    let (parts, body) = req.into_parts();
    if parts.method != Method::POST {
        return Ok((parts, json!({})));
    }
    let Some(raw) = parts.headers.get(header::CONTENT_LENGTH) else {
        return Ok((parts, json!({})));
    };
    let text = raw
        .to_str()
        .map_err(|_| AppError::bad("invalid Content-Length"))?;
    let length: i64 = text
        .parse()
        .map_err(|_| AppError::bad("invalid Content-Length"))?;
    if length < 0 {
        return Err(AppError::bad("invalid Content-Length"));
    }
    if length > MAX_BODY_BYTES as i64 {
        return Err(AppError::PayloadTooLarge);
    }
    if length == 0 {
        return Ok((parts, json!({})));
    }
    let bytes = axum::body::to_bytes(body, length as usize)
        .await
        .map_err(|_| AppError::bad("body must be valid JSON"))?;
    let data: Value =
        serde_json::from_slice(&bytes).map_err(|_| AppError::bad("body must be valid JSON"))?;
    if !data.is_object() {
        return Err(AppError::bad("body must be a JSON object"));
    }
    Ok((parts, data))
}

fn query_map(query: &str) -> Result<HashMap<String, String>, AppError> {
    if query.is_empty() {
        return Ok(HashMap::new());
    }
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if pairs.len() > 50 {
        return Err(AppError::bad("invalid request"));
    }
    let mut map = HashMap::new();
    for (k, v) in pairs {
        map.insert(k, v);
    }
    Ok(map)
}

fn content_len(headers: &HeaderMap) -> Option<i64> {
    headers
        .get(header::CONTENT_LENGTH)?
        .to_str()
        .ok()?
        .parse()
        .ok()
}

fn map_err(err: AppError) -> (u16, Value) {
    match err {
        AppError::PayloadTooLarge => (413, json!({"error": "request body too large"})),
        AppError::Forbidden(m) => (
            403,
            json!({"error": if m.is_empty() { "forbidden".to_string() } else { m }}),
        ),
        AppError::NotFound(m) => (
            404,
            json!({"error": if m.is_empty() { "not found".to_string() } else { m }}),
        ),
        AppError::Conflict => (409, json!({"error": "conflict with existing data"})),
        AppError::BadRequest(m) => (400, json!({"error": m})),
        AppError::Msg(m) => (400, json!({"error": m})),
        AppError::Internal => (500, json!({"error": "internal server error"})),
    }
}

pub fn json_response(
    status: u16,
    body: &Value,
    tls: bool,
    extra: Option<HeaderMap>,
) -> Response<Body> {
    let raw = util::py_dumps(body).into_bytes();
    let mut builder = Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR));
    let headers = builder.headers_mut().expect("headers");
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&raw.len().to_string()).unwrap_or(HeaderValue::from_static("0")),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    if tls {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    }
    if let Some(extra) = extra {
        for (k, v) in extra.iter() {
            headers.insert(k, v.clone());
        }
    }
    builder.body(Body::from(raw)).unwrap_or_else(|_| {
        Response::builder()
            .status(500)
            .body(Body::from(r#"{"error": "internal server error"}"#))
            .expect("response")
    })
}

fn id_param(params: &HashMap<String, String>, key: &str) -> Result<i64, AppError> {
    let raw = params.get(key).cloned().unwrap_or_default();
    parse_int(&Value::String(raw), key, Some(1), None)
}

pub async fn call_route(
    store: &Rcm,
    principal: &Principal,
    kind: KindName,
    params: &HashMap<String, String>,
    query: &HashMap<String, String>,
    body: &Value,
) -> Result<(u16, Value), AppError> {
    match kind {
        KindName::ListPathways => {
            principal.require("read")?;
            Ok((
                200,
                Value::Array(store.list_pathways(&principal.actor).await?),
            ))
        }
        KindName::CreatePathway => {
            principal.require("write")?;
            Ok((201, store.create_pathway(body, &principal.actor).await?))
        }
        KindName::GetPathway => {
            principal.require("read")?;
            Ok((
                200,
                store
                    .get_pathway(id_param(params, "pathway_id")?, &principal.actor)
                    .await?,
            ))
        }
        KindName::ListCases => {
            principal.require("read")?;
            let status = query
                .get("status")
                .filter(|s| !s.is_empty())
                .map(String::as_str);
            let manager = query
                .get("case_manager")
                .filter(|s| !s.is_empty())
                .map(String::as_str);
            let limit = query
                .get("limit")
                .map(|s| Value::String(s.clone()))
                .unwrap_or(json!("200"));
            Ok((
                200,
                Value::Array(
                    store
                        .list_cases(&principal.actor, status, manager, &limit)
                        .await?,
                ),
            ))
        }
        KindName::CreateCase => {
            principal.require("write")?;
            Ok((201, store.create_case(body, &principal.actor).await?))
        }
        KindName::GetCase => {
            principal.require("read")?;
            Ok((
                200,
                store
                    .get_case(id_param(params, "case_id")?, &principal.actor)
                    .await?,
            ))
        }
        KindName::Discharge => {
            principal.require("write")?;
            Ok((
                200,
                store
                    .discharge(
                        id_param(params, "case_id")?,
                        body.get("discharge_date").unwrap_or(&Value::Null),
                        &principal.actor,
                    )
                    .await?,
            ))
        }
        KindName::AddActual => {
            principal.require("write")?;
            Ok((
                201,
                store
                    .add_actual(id_param(params, "case_id")?, body, &principal.actor)
                    .await?,
            ))
        }
        KindName::AddNote => {
            principal.require("write")?;
            Ok((
                201,
                store
                    .add_note(
                        id_param(params, "case_id")?,
                        body.get("note").unwrap_or(&Value::Null),
                        &principal.actor,
                    )
                    .await?,
            ))
        }
        KindName::AddReason => {
            principal.require("write")?;
            Ok((
                201,
                store
                    .add_variance_reason(
                        id_param(params, "case_id")?,
                        body.get("metric").unwrap_or(&Value::Null),
                        body.get("reason").unwrap_or(&Value::Null),
                        &principal.actor,
                    )
                    .await?,
            ))
        }
        KindName::Variance => {
            principal.require("read")?;
            let as_of = query
                .get("as_of")
                .filter(|s| !s.is_empty())
                .map(String::as_str);
            Ok((
                200,
                store
                    .variance(id_param(params, "case_id")?, &principal.actor, as_of)
                    .await?,
            ))
        }
        KindName::Audit => {
            principal.require("admin")?;
            let entity_type = query
                .get("entity_type")
                .filter(|s| !s.is_empty())
                .map(String::as_str);
            let entity_id = query
                .get("entity_id")
                .filter(|s| !s.is_empty())
                .map(String::as_str);
            let limit = query
                .get("limit")
                .map(|s| Value::String(s.clone()))
                .unwrap_or(json!("100"));
            let limit = parse_int(&limit, "limit", Some(1), Some(1000))?;
            Ok((
                200,
                Value::Array(store.audit_events(entity_type, entity_id, limit).await?),
            ))
        }
    }
}

#[derive(Clone, Copy)]
pub enum KindName {
    ListPathways,
    CreatePathway,
    GetPathway,
    ListCases,
    CreateCase,
    GetCase,
    Discharge,
    AddActual,
    AddNote,
    AddReason,
    Variance,
    Audit,
}

fn kind_name(kind: Kind) -> KindName {
    match kind {
        Kind::ListPathways => KindName::ListPathways,
        Kind::CreatePathway => KindName::CreatePathway,
        Kind::GetPathway => KindName::GetPathway,
        Kind::ListCases => KindName::ListCases,
        Kind::CreateCase => KindName::CreateCase,
        Kind::GetCase => KindName::GetCase,
        Kind::Discharge => KindName::Discharge,
        Kind::AddActual => KindName::AddActual,
        Kind::AddNote => KindName::AddNote,
        Kind::AddReason => KindName::AddReason,
        Kind::Variance => KindName::Variance,
        Kind::Audit => KindName::Audit,
    }
}

async fn finish(
    state: &ApiState,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    query: &HashMap<String, String>,
    body: &Value,
) -> Result<Response<Body>, AppError> {
    if *method == Method::GET && path == "/health" {
        return Ok(json_response(
            200,
            &json!({"status": "ok"}),
            state.tls,
            None,
        ));
    }
    if !matches!(*method, Method::GET | Method::POST) {
        return Ok(json_response(
            405,
            &json!({"error": "method not allowed"}),
            state.tls,
            None,
        ));
    }
    let table = routes();
    let candidates: Vec<&RouteDef> = table.iter().filter(|r| r.pattern.is_match(path)).collect();
    if candidates.is_empty() {
        return Ok(json_response(
            404,
            &json!({"error": "route not found"}),
            state.tls,
            None,
        ));
    }
    let method_name = method.as_str();
    let Some(matched) = candidates.iter().copied().find(|r| r.method == method_name) else {
        let mut allow: Vec<&str> = candidates.iter().map(|r| r.method).collect();
        allow.sort();
        allow.dedup();
        let mut extra = HeaderMap::new();
        if let Ok(v) = HeaderValue::from_str(&allow.join(", ")) {
            extra.insert(header::ALLOW, v);
        }
        return Ok(json_response(
            405,
            &json!({"error": "method not allowed"}),
            state.tls,
            Some(extra),
        ));
    };
    let Some(token) = bearer_from(headers) else {
        let mut extra = HeaderMap::new();
        extra.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        return Ok(json_response(
            401,
            &json!({"error": "unauthorized"}),
            state.tls,
            Some(extra),
        ));
    };
    let Some(principal) = state.store.authenticate(&token).await? else {
        let mut extra = HeaderMap::new();
        extra.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        return Ok(json_response(
            401,
            &json!({"error": "unauthorized"}),
            state.tls,
            Some(extra),
        ));
    };
    let mut params = HashMap::new();
    if let Some(caps) = matched.pattern.captures(path) {
        for name in ["case_id", "pathway_id"] {
            if let Some(m) = caps.name(name) {
                params.insert(name.to_string(), m.as_str().to_string());
            }
        }
    }
    principal.require(matched.role)?;
    let (status, value) = call_route(
        &state.store,
        &principal,
        kind_name(matched.kind),
        &params,
        query,
        body,
    )
    .await?;
    Ok(json_response(status, &value, state.tls, None))
}

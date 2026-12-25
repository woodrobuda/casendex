// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.
//
// Server-rendered, no-JavaScript UI. Layout HTML is rendered with minijinja.
// Record text is escaped before it is marked safe.

use std::collections::{HashMap, HashSet, VecDeque};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use axum::body::Body;
use axum::extract::State;
use axum::http::{
    header, HeaderMap, HeaderName, HeaderValue, Method, Request, Response, StatusCode,
};
use axum::Router;
use regex::Regex;
use subtle::ConstantTimeEq;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::set_header::SetResponseHeaderLayer;

use crate::html::{self, Markup, Slot, BASE_CSS};

pub const MAX_FORM_BYTES: usize = 65_536;
pub const SESSION_COOKIE: &str = "ui_session";
pub const IDLE_TIMEOUT_SECONDS: f64 = 15.0 * 60.0;
pub const ABSOLUTE_TIMEOUT_SECONDS: f64 = 8.0 * 60.0 * 60.0;
pub const LOGIN_ATTEMPTS_PER_MINUTE: usize = 10;
const LOOPBACK: &[&str] = &["127.0.0.1", "localhost", "::1"];

const CSP: &str = "default-src 'none'; style-src 'self'; img-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'";

pub type BoxFut<T> = Pin<Box<dyn std::future::Future<Output = T> + Send>>;

#[derive(Clone, Debug)]
pub struct UiUser {
    pub actor: String,
    pub role: String,
    pub token_id: Option<i64>,
}

impl UiUser {
    pub fn new(actor: impl Into<String>, role: impl Into<String>) -> Self {
        Self {
            actor: actor.into(),
            role: role.into(),
            token_id: None,
        }
    }

    pub fn has(&self, role: &str) -> bool {
        let order = ["read", "write", "admin"];
        let have = order.iter().position(|r| *r == self.role).unwrap_or(0);
        let need = order.iter().position(|r| *r == role).unwrap_or(usize::MAX);
        have >= need
    }
}

#[derive(Clone)]
struct Session {
    sid: String,
    user: UiUser,
    csrf: String,
    created: f64,
    last_seen: f64,
    flash: Vec<(String, String)>,
}

pub struct SessionStore {
    idle: f64,
    absolute: f64,
    clock: Arc<dyn Fn() -> f64 + Send + Sync>,
    items: Mutex<HashMap<String, Session>>,
}

impl SessionStore {
    pub fn new(idle: f64, absolute: f64, clock: Arc<dyn Fn() -> f64 + Send + Sync>) -> Self {
        Self {
            idle,
            absolute,
            clock,
            items: Mutex::new(HashMap::new()),
        }
    }

    fn now(&self) -> f64 {
        (self.clock)()
    }

    pub fn issue(&self, user: UiUser) -> (String, String) {
        let session = self.create(user);
        (session.sid, session.csrf)
    }

    pub fn alive(&self, sid: &str) -> bool {
        self.get(sid).is_some()
    }

    fn create(&self, user: UiUser) -> Session {
        let now = self.now();
        let session = Session {
            sid: crate::util::token_urlsafe(32),
            user,
            csrf: crate::util::token_urlsafe(32),
            created: now,
            last_seen: now,
            flash: Vec::new(),
        };
        let mut items = self.items.lock().expect("sessions");
        self.purge(&mut items, now);
        items.insert(session.sid.clone(), session.clone());
        session
    }

    fn get(&self, sid: &str) -> Option<Session> {
        if sid.is_empty() || sid.len() > 128 {
            return None;
        }
        let now = self.now();
        let mut items = self.items.lock().expect("sessions");
        let session = items.get(sid)?.clone();
        if now - session.last_seen > self.idle || now - session.created > self.absolute {
            items.remove(sid);
            return None;
        }
        if let Some(live) = items.get_mut(sid) {
            live.last_seen = now;
        }
        let mut session = session;
        session.last_seen = now;
        Some(session)
    }

    pub fn delete(&self, sid: &str) {
        self.items.lock().expect("sessions").remove(sid);
    }

    pub fn push_flash(&self, sid: &str, kind: &str, message: &str) {
        if let Some(session) = self.items.lock().expect("sessions").get_mut(sid) {
            session.flash.push((kind.to_string(), message.to_string()));
        }
    }

    pub fn take_flash(&self, sid: &str) -> Vec<(String, String)> {
        self.items
            .lock()
            .expect("sessions")
            .get_mut(sid)
            .map(|s| std::mem::take(&mut s.flash))
            .unwrap_or_default()
    }

    fn purge(&self, items: &mut HashMap<String, Session>, now: f64) {
        items.retain(|_, s| now - s.last_seen <= self.idle && now - s.created <= self.absolute);
    }
}

pub struct RateLimiter {
    per_minute: usize,
    clock: Arc<dyn Fn() -> f64 + Send + Sync>,
    hits: Mutex<HashMap<String, VecDeque<f64>>>,
}

impl RateLimiter {
    pub fn new(per_minute: usize, clock: Arc<dyn Fn() -> f64 + Send + Sync>) -> Self {
        Self {
            per_minute,
            clock,
            hits: Mutex::new(HashMap::new()),
        }
    }

    pub fn allow(&self, key: &str) -> bool {
        let now = (self.clock)();
        let mut hits = self.hits.lock().expect("rate");
        let events = hits.entry(key.to_string()).or_default();
        while events.front().is_some_and(|t| now - *t > 60.0) {
            events.pop_front();
        }
        if events.len() >= self.per_minute {
            return false;
        }
        events.push_back(now);
        true
    }
}

#[derive(Debug)]
pub enum PageError {
    Ui(u16, String),
    BadRequest(String),
    NotFound,
    Forbidden,
    Conflict,
    Internal,
}

pub enum PageOut {
    Html(String, Markup),
    Redirect(String),
}

pub struct PageCtx {
    pub params: HashMap<String, String>,
    pub query: HashMap<String, String>,
    pub form: HashMap<String, String>,
    pub user: UiUser,
    pub csrf: String,
    pub sid: String,
    pub sessions: Arc<SessionStore>,
}

impl PageCtx {
    pub fn flash(&self, message: &str) {
        self.sessions.push_flash(&self.sid, "info", message);
    }
}

pub type PageFn = Arc<dyn Fn(PageCtx) -> BoxFut<Result<PageOut, PageError>> + Send + Sync>;
pub type AuthFn = Arc<dyn Fn(String) -> BoxFut<Option<UiUser>> + Send + Sync>;
pub type RevalFn = Arc<dyn Fn(UiUser) -> BoxFut<bool> + Send + Sync>;

pub struct Page {
    pub method: &'static str,
    pub pattern: Regex,
    pub role: &'static str,
    pub name: &'static str,
    pub func: PageFn,
}

pub struct UiApp {
    pub title: String,
    pub banner: String,
    pub login_help: String,
    pub nav: Vec<(&'static str, &'static str, &'static str)>,
    pub pages: Vec<Page>,
    pub stylesheet: String,
    pub allowed_hosts: Mutex<HashSet<String>>,
    pub sessions: Arc<SessionStore>,
    pub limiter: RateLimiter,
    pub tls: AtomicBool,
    pub authenticate: AuthFn,
    pub revalidate: RevalFn,
}

impl UiApp {
    pub fn router(self: &Arc<Self>) -> Router {
        Router::new()
            .fallback(ui_dispatch)
            .with_state(self.clone())
            .layer(SetResponseHeaderLayer::overriding(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ))
            .layer(RequestBodyLimitLayer::new(MAX_FORM_BYTES))
    }
}

fn system_clock() -> Arc<dyn Fn() -> f64 + Send + Sync> {
    let start = Instant::now();
    Arc::new(move || start.elapsed().as_secs_f64())
}

pub fn standard_sessions() -> Arc<SessionStore> {
    Arc::new(SessionStore::new(
        IDLE_TIMEOUT_SECONDS,
        ABSOLUTE_TIMEOUT_SECONDS,
        system_clock(),
    ))
}

async fn ui_dispatch(State(app): State<Arc<UiApp>>, req: Request<Body>) -> Response<Body> {
    let method = req.method().clone();
    let path_for_log = req.uri().path().to_string();
    let mut route_name = "-".to_string();
    let result = dispatch_inner(&app, req, &mut route_name).await;
    let status = result.status().as_u16();
    // Method, route template and status only: never the query string, body or cookie.
    eprintln!("webui.access {} {} {}", method.as_str(), route_name, status);
    let _ = path_for_log;
    result
}

async fn dispatch_inner(
    app: &UiApp,
    req: Request<Body>,
    route_name: &mut String,
) -> Response<Body> {
    let method = req.method().clone();
    if !matches!(method, Method::GET | Method::POST | Method::HEAD) {
        return plain(405, "Method not allowed", app.tls.load(Ordering::Relaxed));
    }
    let head = method == Method::HEAD;
    let method = if head { Method::GET } else { method };
    let path = req.uri().path().to_string();
    let query_raw = req.uri().query().unwrap_or("").to_string();
    let headers = req.headers().clone();
    if !host_ok(app, &headers) {
        return plain(400, "Invalid Host header", app.tls.load(Ordering::Relaxed));
    }
    if path == "/static/ui.css" && method == Method::GET {
        *route_name = "static".into();
        let css = format!("{}{}", BASE_CSS, app.stylesheet);
        return html_response(200, css, "text/css; charset=utf-8", app, None, head);
    }
    let cookie = cookie_value(&headers, SESSION_COOKIE);
    let mut session = cookie.as_deref().and_then(|c| app.sessions.get(c));
    if let Some(current) = &session {
        if !(app.revalidate)(current.user.clone()).await {
            app.sessions.delete(&current.sid);
            session = None;
        }
    }
    if path == "/login" {
        *route_name = "login".into();
        return login(app, &method, &headers, req, session.as_ref(), head).await;
    }
    if path == "/logout" {
        *route_name = "logout".into();
        return logout(app, &method, &headers, req, session.as_ref(), head).await;
    }
    let Some(session) = session else {
        return redirect_response("/login", None, app, head);
    };
    let query = match parse_query(&query_raw) {
        Ok(q) => q,
        Err(err) => return error_page(app, &err, Some(&session), head),
    };
    let candidates: Vec<&Page> = app
        .pages
        .iter()
        .filter(|p| p.pattern.is_match(&path))
        .collect();
    if candidates.is_empty() {
        return error_page(
            app,
            &PageError::Ui(404, "That page does not exist.".into()),
            Some(&session),
            head,
        );
    }
    let Some(matched) = candidates.iter().find(|p| p.method == method.as_str()) else {
        return error_page(
            app,
            &PageError::Ui(405, "That action is not available here.".into()),
            Some(&session),
            head,
        );
    };
    *route_name = matched.name.to_string();
    let form = if method == Method::POST {
        if !same_origin(&headers) {
            return error_page(
                app,
                &PageError::Ui(403, "Cross-site form submissions are refused.".into()),
                Some(&session),
                head,
            );
        }
        match read_form(req).await {
            Ok(form) => form,
            Err(err) => return error_page(app, &err, Some(&session), head),
        }
    } else {
        let _ = req;
        HashMap::new()
    };
    if !ct_eq(
        form.get("csrf").map(|s| s.as_str()).unwrap_or(""),
        &session.csrf,
    ) && method == Method::POST
    {
        return error_page(
            app,
            &PageError::Ui(
                403,
                "Your form expired or was not sent from this site. Reload and try again.".into(),
            ),
            Some(&session),
            head,
        );
    }
    if !session.user.has(matched.role) {
        return error_page(
            app,
            &PageError::Ui(403, "Your role does not allow this page or action.".into()),
            Some(&session),
            head,
        );
    }
    let mut params = HashMap::new();
    if let Some(caps) = matched.pattern.captures(&path) {
        for name in matched.pattern.capture_names().flatten() {
            if let Some(m) = caps.name(name) {
                params.insert(name.to_string(), m.as_str().to_string());
            }
        }
    }
    let ctx = PageCtx {
        params,
        query,
        form,
        user: session.user.clone(),
        csrf: session.csrf.clone(),
        sid: session.sid.clone(),
        sessions: app.sessions.clone(),
    };
    match (matched.func)(ctx).await {
        Ok(PageOut::Redirect(loc)) => redirect_response(&loc, None, app, head),
        Ok(PageOut::Html(title, body)) => {
            let session = app.sessions.get(&session.sid).unwrap_or(session);
            page(app, &title, &body, Some(&session), 200, None, head)
        }
        Err(err) => {
            let session = app.sessions.get(&session.sid).unwrap_or(session);
            error_page(app, &err, Some(&session), head)
        }
    }
}

fn ct_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

async fn login(
    app: &UiApp,
    method: &Method,
    headers: &HeaderMap,
    req: Request<Body>,
    session: Option<&Session>,
    head: bool,
) -> Response<Body> {
    if method == Method::GET {
        if session.is_some() {
            return redirect_response("/", None, app, head);
        }
        return login_page(app, "", 200, session, head);
    }
    if method != Method::POST {
        return error_page(
            app,
            &PageError::Ui(405, "That action is not available here.".into()),
            session,
            head,
        );
    }
    if !same_origin(headers) {
        return error_page(
            app,
            &PageError::Ui(403, "Cross-site form submissions are refused.".into()),
            session,
            head,
        );
    }
    let client = client_key(headers);
    if !app.limiter.allow(&client) {
        return login_page(
            app,
            "Too many sign-in attempts. Wait a minute and try again.",
            429,
            session,
            head,
        );
    }
    let form = match read_form(req).await {
        Ok(form) => form,
        Err(err) => return error_page(app, &err, session, head),
    };
    let token = form
        .get("token")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let user = if token.is_empty() || token.len() > 512 {
        None
    } else {
        (app.authenticate)(token).await
    };
    let Some(user) = user else {
        return login_page(
            app,
            "Sign-in failed. Check the access token.",
            401,
            session,
            head,
        );
    };
    if let Some(old) = session {
        app.sessions.delete(&old.sid);
    }
    let fresh = app.sessions.create(user);
    let cookie = set_cookie(&fresh.sid, app.tls.load(Ordering::Relaxed), None);
    redirect_response("/", Some(cookie), app, head)
}

async fn logout(
    app: &UiApp,
    method: &Method,
    headers: &HeaderMap,
    req: Request<Body>,
    session: Option<&Session>,
    head: bool,
) -> Response<Body> {
    if method != Method::POST {
        return error_page(
            app,
            &PageError::Ui(405, "Use the Sign out button.".into()),
            session,
            head,
        );
    }
    let Some(session) = session else {
        return redirect_response("/login", None, app, head);
    };
    if !same_origin(headers) {
        return error_page(
            app,
            &PageError::Ui(403, "Cross-site form submissions are refused.".into()),
            Some(session),
            head,
        );
    }
    let form = match read_form(req).await {
        Ok(form) => form,
        Err(err) => return error_page(app, &err, Some(session), head),
    };
    if !ct_eq(
        form.get("csrf").map(|s| s.as_str()).unwrap_or(""),
        &session.csrf,
    ) {
        return error_page(
            app,
            &PageError::Ui(
                403,
                "Your form expired or was not sent from this site. Reload and try again.".into(),
            ),
            Some(session),
            head,
        );
    }
    app.sessions.delete(&session.sid);
    let cookie = set_cookie("", app.tls.load(Ordering::Relaxed), Some(0));
    redirect_response("/login", Some(cookie), app, head)
}

fn login_page(
    app: &UiApp,
    error: &str,
    status: u16,
    session: Option<&Session>,
    head: bool,
) -> Response<Body> {
    let err = if error.is_empty() {
        Markup::empty()
    } else {
        html::render(
            "<p class=\"flash error\" role=\"alert\">{e}</p>",
            &[("e", Slot::Text(error.into()))],
        )
        .unwrap_or(Markup::empty())
    };
    let content = html::render(
        "{err}<p>{help}</p><form method=\"post\" action=\"/login\" autocomplete=\"off\"><label for=\"token\">Access token</label><input id=\"token\" name=\"token\" type=\"password\" required maxlength=\"512\" autocomplete=\"off\" spellcheck=\"false\"><button type=\"submit\">Sign in</button></form>",
        &[("err", Slot::Html(err)), ("help", Slot::Text(app.login_help.clone()))],
    )
    .unwrap_or(Markup::empty());
    let card = html::render(
        "<div class=\"card login\">{c}</div>",
        &[("c", Slot::Html(content))],
    )
    .unwrap_or(Markup::empty());
    page(app, "Sign in", &card, session, status, None, head)
}

fn page(
    app: &UiApp,
    title: &str,
    content: &Markup,
    session: Option<&Session>,
    status: u16,
    extra: Option<HeaderMap>,
    head: bool,
) -> Response<Body> {
    let (nav, account, flash) = if let Some(session) = session {
        let mut items = Vec::new();
        for (href, label, role) in &app.nav {
            if session.user.has(role) {
                let attr = if false {
                    Markup::new(" aria-current=\"page\"")
                } else {
                    Markup::empty()
                };
                let _ = attr;
                let current = Markup::empty();
                if let Ok(item) = html::render(
                    "<li><a href=\"{href}\"{attr}>{label}</a></li>",
                    &[
                        ("href", Slot::Text((*href).into())),
                        ("attr", Slot::Html(current)),
                        ("label", Slot::Text((*label).into())),
                    ],
                ) {
                    items.push(item);
                }
            }
        }
        let nav = html::render(
            "<nav aria-label=\"Main\"><ul>{items}</ul></nav>",
            &[("items", Slot::Html(html::join(&items)))],
        )
        .unwrap_or(Markup::empty());
        let account = html::render(
            "<div class=\"account\"><span>Signed in as <strong>{actor}</strong> ({role})</span><form class=\"inline\" method=\"post\" action=\"/logout\"><input type=\"hidden\" name=\"csrf\" value=\"{csrf}\"><button type=\"submit\">Sign out</button></form></div>",
            &[
                ("actor", Slot::Text(session.user.actor.clone())),
                ("role", Slot::Text(session.user.role.clone())),
                ("csrf", Slot::Text(session.csrf.clone())),
            ],
        )
        .unwrap_or(Markup::empty());
        let flashes = app.sessions.take_flash(&session.sid);
        let flash = html::join(
            &flashes
                .iter()
                .filter_map(|(k, m)| {
                    html::render(
                        "<p class=\"flash {kind}\" role=\"status\">{msg}</p>",
                        &[
                            ("kind", Slot::Text(k.clone())),
                            ("msg", Slot::Text(m.clone())),
                        ],
                    )
                    .ok()
                })
                .collect::<Vec<_>>(),
        );
        (nav, account, flash)
    } else {
        (Markup::empty(), Markup::empty(), Markup::empty())
    };
    let body = html::layout(
        title,
        &app.title,
        &nav,
        &account,
        &app.banner,
        &flash,
        content,
    );
    html_response(status, body, "text/html; charset=utf-8", app, extra, head)
}

fn error_page(
    app: &UiApp,
    err: &PageError,
    session: Option<&Session>,
    head: bool,
) -> Response<Body> {
    let (status, message) = match err {
        PageError::Ui(status, message) => (*status, message.clone()),
        PageError::BadRequest(message) => (400, message.clone()),
        PageError::NotFound => (
            404,
            "That record does not exist or is not visible to you.".into(),
        ),
        PageError::Forbidden => (403, "Your role does not allow this page or action.".into()),
        PageError::Conflict => (409, "That change conflicts with existing data.".into()),
        PageError::Internal => (500, "The request could not be completed.".into()),
    };
    let titles = [
        (400u16, "Request not accepted"),
        (401, "Sign in required"),
        (403, "Not permitted"),
        (404, "Not found"),
        (405, "Method not allowed"),
        (409, "Conflict"),
        (413, "Too large"),
        (415, "Unsupported form"),
        (429, "Too many attempts"),
        (500, "Something went wrong"),
    ];
    let title = titles
        .iter()
        .find(|(c, _)| *c == status)
        .map(|(_, t)| *t)
        .unwrap_or("Error");
    let content = html::render(
        "<p role=\"alert\">{message}</p><p><a href=\"/\">Return to the start page</a></p>",
        &[("message", Slot::Text(message))],
    )
    .unwrap_or(Markup::empty());
    page(app, title, &content, session, status, None, head)
}

fn html_response(
    status: u16,
    body: String,
    content_type: &str,
    app: &UiApp,
    extra: Option<HeaderMap>,
    head: bool,
) -> Response<Body> {
    let raw = body.into_bytes();
    let len = raw.len();
    let mut builder = Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR));
    let headers = builder.headers_mut().expect("headers");
    insert(headers, header::CONTENT_TYPE, content_type);
    insert(headers, header::CONTENT_LENGTH, &len.to_string());
    security_headers(headers, app.tls.load(Ordering::Relaxed));
    if let Some(extra) = extra {
        for (k, v) in extra.iter() {
            headers.insert(k, v.clone());
        }
    }
    let payload = if head { Body::empty() } else { Body::from(raw) };
    builder
        .body(payload)
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

fn redirect_response(
    location: &str,
    cookie: Option<String>,
    app: &UiApp,
    head: bool,
) -> Response<Body> {
    let mut extra = HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(location) {
        extra.insert(header::LOCATION, v);
    }
    if let Some(cookie) = cookie {
        if let Ok(v) = HeaderValue::from_str(&cookie) {
            extra.insert(header::SET_COOKIE, v);
        }
    }
    html_response(
        303,
        String::new(),
        "text/html; charset=utf-8",
        app,
        Some(extra),
        head,
    )
}

fn plain(status: u16, body: &str, tls: bool) -> Response<Body> {
    let raw = body.as_bytes().to_vec();
    let len = raw.len();
    let mut builder =
        Response::builder().status(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST));
    let headers = builder.headers_mut().expect("headers");
    insert(headers, header::CONTENT_TYPE, "text/plain; charset=utf-8");
    insert(headers, header::CONTENT_LENGTH, &len.to_string());
    security_headers(headers, tls);
    builder
        .body(Body::from(raw))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

fn security_headers(headers: &mut HeaderMap, tls: bool) {
    insert(headers, header::CONTENT_SECURITY_POLICY, CSP);
    insert(headers, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    insert(headers, header::X_FRAME_OPTIONS, "DENY");
    insert(headers, header::REFERRER_POLICY, "no-referrer");
    insert(headers, header::CACHE_CONTROL, "no-store");
    insert(
        headers,
        HeaderName::from_static("cross-origin-opener-policy"),
        "same-origin",
    );
    insert(
        headers,
        HeaderName::from_static("cross-origin-resource-policy"),
        "same-origin",
    );
    insert(
        headers,
        HeaderName::from_static("permissions-policy"),
        "camera=(), microphone=(), geolocation=()",
    );
    if tls {
        insert(
            headers,
            header::STRICT_TRANSPORT_SECURITY,
            "max-age=31536000",
        );
    }
}

fn insert(headers: &mut HeaderMap, name: HeaderName, value: &str) {
    if let Ok(v) = HeaderValue::from_str(value) {
        headers.insert(name, v);
    }
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let mut bits = part.trim().splitn(2, '=');
        let key = bits.next().unwrap_or("");
        let value = bits.next().unwrap_or("");
        if key == name {
            return Some(value.to_string());
        }
    }
    None
}

fn host_ok(app: &UiApp, headers: &HeaderMap) -> bool {
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    if host.is_empty() {
        return false;
    }
    let name = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("").to_string()
    } else if host.chars().filter(|c| *c == ':').count() == 1 {
        host.rsplit_once(':')
            .map(|(h, _)| h.to_string())
            .unwrap_or_else(|| host.to_string())
    } else {
        host.to_string()
    };
    let allowed = app.allowed_hosts.lock().expect("hosts");
    allowed.contains("*") || allowed.iter().any(|h| h.eq_ignore_ascii_case(&name))
}

fn same_origin(headers: &HeaderMap) -> bool {
    let fetch = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok());
    if let Some(site) = fetch {
        if site != "same-origin" && site != "none" {
            return false;
        }
    }
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return true;
    };
    if origin == "null" {
        return fetch == Some("same-origin");
    }
    let netloc = origin
        .split("://")
        .nth(1)
        .unwrap_or(origin)
        .split('/')
        .next()
        .unwrap_or("");
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    netloc == host
}

async fn read_form(req: Request<Body>) -> Result<HashMap<String, String>, PageError> {
    let headers = req.headers().clone();
    let Some(raw_len) = headers.get(header::CONTENT_LENGTH) else {
        return Ok(HashMap::new());
    };
    let length: i64 = raw_len
        .to_str()
        .ok()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| PageError::Ui(400, "Invalid request.".into()))?;
    if length < 0 {
        return Err(PageError::Ui(400, "Invalid request.".into()));
    }
    if length > MAX_FORM_BYTES as i64 {
        return Err(PageError::Ui(
            413,
            "The submitted form is too large.".into(),
        ));
    }
    let ctype = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if length == 0 {
        return Ok(HashMap::new());
    }
    if ctype != "application/x-www-form-urlencoded" {
        return Err(PageError::Ui(
            415,
            "Forms must be submitted as application/x-www-form-urlencoded.".into(),
        ));
    }
    let bytes = axum::body::to_bytes(req.into_body(), length as usize)
        .await
        .map_err(|_| PageError::Ui(400, "Invalid form encoding.".into()))?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| PageError::Ui(400, "Invalid form encoding.".into()))?;
    let pairs: Vec<(String, String)> = form_urlencoded::parse(text.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if pairs.len() > 100 {
        return Err(PageError::Ui(400, "Invalid form encoding.".into()));
    }
    let mut map = HashMap::new();
    for (k, v) in pairs {
        map.insert(k, v);
    }
    Ok(map)
}

fn parse_query(query: &str) -> Result<HashMap<String, String>, PageError> {
    if query.is_empty() {
        return Ok(HashMap::new());
    }
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if pairs.len() > 50 {
        return Err(PageError::BadRequest("invalid request".into()));
    }
    let mut map = HashMap::new();
    for (k, v) in pairs {
        map.insert(k, v);
    }
    Ok(map)
}

fn set_cookie(value: &str, tls: bool, max_age: Option<i64>) -> String {
    let mut cookie = format!("{SESSION_COOKIE}={value}; Path=/; HttpOnly; SameSite=Strict");
    if tls {
        cookie.push_str("; Secure");
    }
    if let Some(age) = max_age {
        cookie.push_str(&format!("; Max-Age={age}"));
    }
    cookie
}

fn client_key(_headers: &HeaderMap) -> String {
    "127.0.0.1".to_string()
}

pub fn loopback_hosts() -> HashSet<String> {
    LOOPBACK.iter().map(|s| (*s).to_string()).collect()
}

pub fn require_confirmation(form: &HashMap<String, String>) -> Result<String, PageError> {
    if form.get("confirm").map(String::as_str) != Some("yes") {
        return Err(PageError::Ui(
            400,
            "Tick the confirmation box to confirm this action.".into(),
        ));
    }
    let reason = form
        .get("reason")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if reason.is_empty() {
        return Err(PageError::Ui(
            400,
            "A reason is required for this action.".into(),
        ));
    }
    if reason.chars().count() > 2000 {
        return Err(PageError::Ui(
            400,
            "The reason must be at most 2000 characters.".into(),
        ));
    }
    if reason
        .chars()
        .any(|ch| (ch as u32) < 32 && !matches!(ch, '\t' | '\n' | '\r'))
    {
        return Err(PageError::Ui(
            400,
            "The reason contains control characters.".into(),
        ));
    }
    Ok(reason)
}

/// Current path is not known inside `page`, so aria-current is applied by the caller via nav markup.
pub fn nav_current(path: &str, href: &str) -> Markup {
    if path == href {
        Markup::new(" aria-current=\"page\"")
    } else {
        Markup::empty()
    }
}

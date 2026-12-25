// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.
//
// Advisory, read-only AI. Adapted from this repo's Python MCP layer and the
// shared design used by the riaguard Rust port: one kill switch (off by default),
// pluggable OpenAI-compatible backend, local loopback by default, redaction,
// bearer roles, and an AI audit log. No tool can write, send, or execute.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use hmac::{Hmac, Mac};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Column, ConnectOptions, Connection, Row, SqliteConnection};

use crate::error::AppError;
use crate::money::{fmt, fmt_qty, length_of_stay};
use crate::store::Rcm;
use crate::util;

type HmacSha256 = Hmac<Sha256>;

const DISABLED: &str = "AI access is disabled. Set REPO_AI_ENABLED=1 (and leave REPO_AI_DISABLED unset) to enable it; REPO_AI_DISABLED=1 always keeps it off. Nothing was started and no model was contacted.";

pub fn ai_enabled(env: &HashMap<String, String>) -> bool {
    let disabled = env
        .get("REPO_AI_DISABLED")
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(disabled.as_str(), "" | "0" | "false" | "no" | "off") {
        return false;
    }
    let enabled = env
        .get("REPO_AI_ENABLED")
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    matches!(enabled.as_str(), "1" | "true" | "yes" | "on")
}

pub fn disabled_message() -> &'static str {
    DISABLED
}

#[derive(Clone, Debug)]
pub struct Principal {
    pub id: String,
    pub role: String,
    pub channel: String,
}

impl Principal {
    pub fn new(id: impl Into<String>, role: &str, channel: &str) -> Result<Self, String> {
        let id = id.into();
        if id.is_empty() || id.len() > 128 {
            return Err("principal id must be 1-128 characters".into());
        }
        if role != "viewer" && role != "analyst" {
            return Err("role must be viewer or analyst".into());
        }
        if !matches!(channel, "mcp" | "web" | "cli" | "test") {
            return Err("unknown channel".into());
        }
        Ok(Self {
            id,
            role: role.into(),
            channel: channel.into(),
        })
    }

    pub fn has(&self, role: &str) -> bool {
        let order = ["viewer", "analyst"];
        let have = order.iter().position(|r| *r == self.role).unwrap_or(0);
        let need = order.iter().position(|r| *r == role).unwrap_or(usize::MAX);
        have >= need
    }
}

const WRITE_VERBS: &[&str] = &[
    "add",
    "apply",
    "approve",
    "assign",
    "book",
    "cancel",
    "commit",
    "create",
    "decide",
    "delete",
    "discharge",
    "drop",
    "exec",
    "execute",
    "grant",
    "import",
    "insert",
    "link",
    "merge",
    "migrate",
    "post",
    "publish",
    "put",
    "reject",
    "remove",
    "resolve",
    "revoke",
    "rotate",
    "send",
    "set",
    "submit",
    "unlink",
    "unmerge",
    "update",
    "upsert",
    "write",
];

pub struct Tool {
    pub name: String,
    pub description: String,
    pub min_role: String,
    pub parameters: Value,
    handler: Arc<dyn Fn(Value, Principal) -> Result<Value, String> + Send + Sync>,
}

impl Tool {
    pub fn new(
        name: &str,
        description: &str,
        min_role: &str,
        parameters: Value,
        handler: impl Fn(Value, Principal) -> Result<Value, String> + Send + Sync + 'static,
    ) -> Result<Self, String> {
        if !regex_ok(name) {
            return Err("tool names must match ^[a-z][a-z0-9_]{1,63}$".into());
        }
        if looks_writable(name) {
            return Err(format!(
                "tool name {name:?} looks like a write operation; the AI layer is read-only"
            ));
        }
        if min_role != "viewer" && min_role != "analyst" {
            return Err("min_role must be a known role".into());
        }
        if parameters.get("type").and_then(|v| v.as_str()) != Some("object") {
            return Err("tool parameters must be a JSON-schema object".into());
        }
        if parameters
            .get("additionalProperties")
            .and_then(|v| v.as_bool())
            == Some(true)
        {
            return Err("tool parameters must set additionalProperties to false".into());
        }
        Ok(Self {
            name: name.into(),
            description: description.into(),
            min_role: min_role.into(),
            parameters,
            handler: Arc::new(handler),
        })
    }
}

fn regex_ok(name: &str) -> bool {
    let chars: Vec<char> = name.chars().collect();
    (2..=64).contains(&chars.len())
        && chars[0].is_ascii_lowercase()
        && chars
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_')
}

fn looks_writable(name: &str) -> bool {
    let parts: Vec<&str> = name.split('_').collect();
    parts.iter().any(|p| WRITE_VERBS.contains(p))
}

pub struct Redactor {
    keys: Vec<String>,
}

impl Redactor {
    pub fn new(extra: &[&str]) -> Self {
        let mut keys = vec![
            "password",
            "passwd",
            "password_hash",
            "secret",
            "token",
            "access_token",
            "api_key",
            "authorization",
            "cookie",
            "ssn",
            "social_security_number",
            "ssn_plain",
            "ssn_token",
            "ssn_last4",
            "ssn_masked",
            "token_sha256",
            "record_id",
            "comments",
        ]
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<_>>();
        keys.extend(extra.iter().map(|s| (*s).to_string()));
        Self {
            keys: keys.into_iter().map(|k| k.to_ascii_lowercase()).collect(),
        }
    }

    pub fn value(&self, value: &Value) -> Value {
        match value {
            Value::Object(map) => {
                let mut out = Map::new();
                for (k, v) in map {
                    if self.keys.iter().any(|s| k.eq_ignore_ascii_case(s)) {
                        out.insert(k.clone(), json!("[REDACTED]"));
                    } else {
                        out.insert(k.clone(), self.value(v));
                    }
                }
                Value::Object(out)
            }
            Value::Array(items) => Value::Array(items.iter().map(|v| self.value(v)).collect()),
            Value::String(s) => Value::String(self.text(s.clone())),
            other => other.clone(),
        }
    }

    pub fn text(&self, mut value: String) -> String {
        value = replace_ssn(&value);
        value = replace_card(&value);
        value = replace_id9(&value);
        value = replace_email(&value);
        value = replace_phone(&value);
        value = replace_bearer(&value);
        value
    }
}

fn replace_card(value: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = value.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            let mut digits = 0;
            while i < chars.len()
                && (chars[i].is_ascii_digit() || chars[i] == ' ' || chars[i] == '-')
            {
                if chars[i].is_ascii_digit() {
                    digits += 1;
                }
                i += 1;
            }
            if (13..=16).contains(&digits) {
                out.push_str("[CARD]");
            } else {
                out.extend(chars[start..i].iter());
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn replace_email(value: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = value.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_alphanumeric() || matches!(chars[i], '.' | '_' | '%' | '+' | '-') {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric()
                    || matches!(chars[i], '.' | '_' | '%' | '+' | '-' | '@'))
            {
                i += 1;
            }
            let slice: String = chars[start..i].iter().collect();
            if slice.contains('@') && slice.split('@').nth(1).is_some_and(|d| d.contains('.')) {
                out.push_str("[EMAIL]");
            } else {
                out.push_str(&slice);
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn replace_phone(value: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = value.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '(' || chars[i].is_ascii_digit() {
            let start = i;
            let mut digits = 0;
            while i < chars.len()
                && (chars[i].is_ascii_digit() || matches!(chars[i], '(' | ')' | '-' | '.' | ' '))
            {
                if chars[i].is_ascii_digit() {
                    digits += 1;
                }
                i += 1;
                if digits > 10 {
                    break;
                }
            }
            if digits == 10 {
                out.push_str("[PHONE]");
            } else {
                out.extend(chars[start..i].iter());
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn replace_ssn(value: &str) -> String {
    let mut out = String::new();
    let b = value.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if i + 11 <= b.len()
            && b[i].is_ascii_digit()
            && b[i + 3] == b'-'
            && b[i + 6] == b'-'
            && b[i + 1].is_ascii_digit()
            && b[i + 2].is_ascii_digit()
            && b[i + 4].is_ascii_digit()
            && b[i + 5].is_ascii_digit()
            && (i + 7..i + 11).all(|j| b[j].is_ascii_digit())
            && (i == 0 || !b[i - 1].is_ascii_alphanumeric())
        {
            out.push_str("[SSN]");
            i += 11;
        } else {
            out.push(b[i] as char);
            i += 1;
        }
    }
    out
}

fn replace_id9(value: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = value.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if i + 9 <= chars.len()
            && chars[i..i + 9].iter().all(|c| c.is_ascii_digit())
            && (i == 0 || !chars[i - 1].is_ascii_digit() && chars[i - 1] != '-')
            && (i + 9 == chars.len() || !chars[i + 9].is_ascii_digit() && chars[i + 9] != '-')
        {
            out.push_str("[ID9]");
            i += 9;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn replace_bearer(value: &str) -> String {
    let lower = value.to_ascii_lowercase();
    if let Some(idx) = lower.find("bearer ") {
        let rest = idx + "bearer ".len();
        if value.len() >= rest + 8 {
            return format!("{}bearer [REDACTED]", &value[..idx]);
        }
    }
    value.to_string()
}

pub struct AuditLog {
    path: Option<std::path::PathBuf>,
    key: Vec<u8>,
    prev: Mutex<String>,
    recent: Mutex<Vec<Value>>,
}

impl AuditLog {
    pub fn new(path: Option<&Path>) -> Self {
        let mut key = vec![0u8; 32];
        getrandom::getrandom(&mut key).ok();
        Self {
            path: path.map(|p| p.to_path_buf()),
            key,
            prev: Mutex::new("0".repeat(64)),
            recent: Mutex::new(Vec::new()),
        }
    }

    pub fn record(
        &self,
        principal: &Principal,
        tool: &str,
        arguments: &Value,
        outcome: &str,
    ) -> Value {
        let keys: Vec<String> = arguments
            .as_object()
            .map(|m| {
                let mut k: Vec<_> = m.keys().cloned().collect();
                k.sort();
                k.truncate(20);
                k
            })
            .unwrap_or_default();
        let digest = self.args_digest(arguments);
        let mut entry = json!({
            "event": "tool_call",
            "actor": principal.id,
            "role": principal.role,
            "channel": principal.channel,
            "tool": tool,
            "arg_keys": keys,
            "args_hmac": digest,
            "outcome": outcome,
        });
        let mut prev = self.prev.lock().expect("audit");
        entry["prev"] = json!(prev.clone());
        let hash = hex::encode(Sha256::digest(
            format!("{prev}{}", util::py_dumps(&entry)).as_bytes(),
        ));
        entry["hash"] = json!(hash.clone());
        *prev = hash;
        if let Some(path) = &self.path {
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                use std::io::Write;
                let _ = writeln!(file, "{}", util::py_dumps(&entry));
            }
        }
        self.recent.lock().expect("recent").push(entry.clone());
        // Never log argument values or tool results.
        eprintln!(
            "ai tool_call actor={} tool={tool} outcome={outcome}",
            principal.id
        );
        entry
    }

    fn args_digest(&self, arguments: &Value) -> String {
        let mut mac = HmacSha256::new_from_slice(&self.key).expect("hmac");
        mac.update(util::py_dumps(arguments).as_bytes());
        hex::encode(mac.finalize().into_bytes())[..32].to_string()
    }

    pub fn recent(&self) -> Vec<Value> {
        self.recent.lock().expect("recent").clone()
    }
}

pub struct ToolRegistry {
    tools: Vec<Tool>,
    pub audit: AuditLog,
    pub redactor: Redactor,
}

impl ToolRegistry {
    pub fn call(
        &self,
        principal: &Principal,
        name: &str,
        arguments: &Value,
    ) -> Result<Value, String> {
        let started = Instant::now();
        let tool_name = if regex_ok(name) { name } else { "<invalid>" };
        let mut outcome = "error";
        let result = (|| {
            let Some(tool) = self.tools.iter().find(|t| t.name == name) else {
                return Err("unknown tool".into());
            };
            if !principal.has(&tool.min_role) {
                outcome = "denied";
                return Err(format!(
                    "the '{}' AI role is required for '{}'",
                    tool.min_role, tool.name
                ));
            }
            let raw = (tool.handler)(arguments.clone(), principal.clone())?;
            outcome = "ok";
            Ok(self.redactor.value(&raw))
        })();
        let _ = started;
        self.audit.record(principal, tool_name, arguments, outcome);
        result
    }

    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = self.tools.iter().map(|t| t.name.clone()).collect();
        names.sort();
        names
    }

    pub fn available(&self, principal: &Principal) -> Vec<&Tool> {
        self.tools
            .iter()
            .filter(|t| principal.has(&t.min_role))
            .collect()
    }
}

#[derive(Clone)]
pub struct BackendConfig {
    pub enabled: bool,
    pub base_url: String,
    pub model: String,
    api_key: String,
    pub allow_remote: bool,
}

impl std::fmt::Debug for BackendConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackendConfig")
            .field("enabled", &self.enabled)
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field(
                "api_key",
                &if self.api_key.is_empty() {
                    "none"
                } else {
                    "[REDACTED]"
                },
            )
            .field("allow_remote", &self.allow_remote)
            .finish()
    }
}

impl BackendConfig {
    pub fn from_env(env: &HashMap<String, String>) -> Result<Self, String> {
        let allow_remote = matches!(
            env.get("REPO_AI_ALLOW_REMOTE_BACKEND")
                .map(|s| s.trim().to_ascii_lowercase())
                .as_deref(),
            Some("1") | Some("true") | Some("yes") | Some("on")
        );
        let key_var = env
            .get("REPO_AI_API_KEY_ENV")
            .map(|s| s.as_str())
            .unwrap_or("REPO_AI_API_KEY");
        Ok(Self {
            enabled: ai_enabled(env),
            base_url: env.get("REPO_AI_BASE_URL").cloned().unwrap_or_default(),
            model: env.get("REPO_AI_MODEL").cloned().unwrap_or_default(),
            api_key: env.get(key_var).cloned().unwrap_or_default(),
            allow_remote,
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.enabled {
            return Err(
                "AI access is disabled (kill switch: REPO_AI_ENABLED/REPO_AI_DISABLED)".into(),
            );
        }
        if self.base_url.is_empty() || self.model.is_empty() {
            return Err("REPO_AI_BASE_URL and REPO_AI_MODEL must both be set".into());
        }
        endpoint_allowed(&self.base_url, self.allow_remote)
    }
}

pub fn endpoint_allowed(url: &str, allow_remote: bool) -> Result<(), String> {
    let rest = url
        .strip_prefix("https://")
        .map(|r| ("https", r))
        .or_else(|| url.strip_prefix("http://").map(|r| ("http", r)))
        .ok_or_else(|| "REPO_AI_BASE_URL must be an http(s) URL".to_string())?;
    if url.contains('@') || url.contains('?') || url.contains('#') {
        return Err("REPO_AI_BASE_URL must not contain credentials, a query or a fragment".into());
    }
    let host = rest
        .1
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");
    let local = is_local(host);
    if !local && !allow_remote {
        return Err(
            "refusing a non-local model endpoint; set REPO_AI_ALLOW_REMOTE_BACKEND=1 after confirming the provider may receive this data"
                .into(),
        );
    }
    if !local && rest.0 != "https" {
        return Err("remote model endpoints must use https".into());
    }
    Ok(())
}

fn is_local(host: &str) -> bool {
    let host = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1") {
        return true;
    }
    if let Some((a, rest)) = host.split_once('.') {
        if let (Ok(a), Some((b, _))) = (a.parse::<u8>(), rest.split_once('.')) {
            let b: u8 = b.parse().unwrap_or(255);
            return a == 10 || (a == 192 && b == 168) || (a == 172 && (16..=31).contains(&b));
        }
    }
    false
}

pub struct Runtime {
    pub registry: ToolRegistry,
    pub config: BackendConfig,
    pub ai_enabled: bool,
    pub database: std::path::PathBuf,
}

pub fn build_runtime(broker: &Rcm, env: &HashMap<String, String>) -> Result<Runtime, String> {
    if !ai_enabled(env) {
        return Err(DISABLED.into());
    }
    let config = BackendConfig::from_env(env)?;
    if !config.base_url.is_empty() || !config.model.is_empty() {
        config.validate()?;
    }
    let registry = registry_for(broker, env.get("REPO_AI_AUDIT_LOG").map(Path::new))?;
    Ok(Runtime {
        registry,
        config,
        ai_enabled: true,
        database: broker.path().to_path_buf(),
    })
}

fn registry_for(broker: &Rcm, audit_path: Option<&Path>) -> Result<ToolRegistry, String> {
    let path = broker.path().to_path_buf();
    let tools = rcm_tools(path)?;
    Ok(ToolRegistry {
        tools,
        audit: AuditLog::new(audit_path),
        redactor: Redactor::new(&[
            "patient_code",
            "first_name",
            "last_name",
            "chief_complaint",
            "note",
        ]),
    })
}

fn rcm_tools(path: std::path::PathBuf) -> Result<Vec<Tool>, String> {
    let empty = json!({"type":"object","properties":{},"additionalProperties":false});
    let status = json!({"type":"object","properties":{"status":{"type":"string"}},"additionalProperties":false});
    let case_args = json!({"type":"object","properties":{"case_id":{"type":"integer"},"as_of":{"type":"string"}},"required":["case_id"],"additionalProperties":false});
    let pathway_args = json!({"type":"object","properties":{"pathway_id":{"type":"integer"}},"required":["pathway_id"],"additionalProperties":false});
    let list_args = json!({"type":"object","properties":{"status":{"type":"string"},"pathway_id":{"type":"integer"},"as_of":{"type":"string"},"limit":{"type":"integer"}},"additionalProperties":false});
    let p = path.clone();
    let portfolio = Tool::new(
        "portfolio_summary",
        "Case counts by status, active pathways, total expected vs actual charges and cost.",
        "viewer",
        empty.clone(),
        move |_, _| portfolio_summary(&p),
    )?;
    let p = path.clone();
    let pathways = Tool::new(
        "list_pathways",
        "Active care pathways with expected LOS/costs and case counts.",
        "viewer",
        empty.clone(),
        move |_, _| list_pathways(&p),
    )?;
    let p = path.clone();
    let pathway = Tool::new(
        "get_pathway",
        "One pathway's planned resource items by day.",
        "viewer",
        pathway_args,
        move |args, _| get_pathway(&p, &args),
    )?;
    let p = path.clone();
    let by_path = Tool::new(
        "variance_by_pathway",
        "Per-pathway variance totals and average LOS (aggregate).",
        "viewer",
        status.clone(),
        move |args, _| variance_by_pathway(&p, &args),
    )?;
    let p = path.clone();
    let cases = Tool::new(
        "list_cases",
        "Cases (codes, dates, LOS and money variance; no patient names).",
        "analyst",
        list_args,
        move |args, _| list_cases(&p, &args),
    )?;
    let p = path.clone();
    let variance = Tool::new("case_variance", "Explain one case's expected-vs-actual variance: LOS, money, actual vs planned resources by department, recorded variance reasons.", "analyst", case_args.clone(), move |args, _| case_variance(&p, &args))?;
    let p = path.clone();
    let explain = Tool::new("explain_variance", "Advisory explanation of why a case differs from expected, with exact figures. Nothing is written.", "analyst", case_args.clone(), move |args, _| explain_variance(&p, &args))?;
    let p = path.clone();
    let outliers = Tool::new(
        "summarize_outliers",
        "Advisory summary of cases and resources with unusual cost or timing. Nothing is written.",
        "analyst",
        empty.clone(),
        move |_, _| summarize_outliers(&p),
    )?;
    let p = path.clone();
    let narrative = Tool::new(
        "draft_variance_narrative",
        "Draft a management variance narrative for human review. Nothing is written or sent.",
        "analyst",
        status,
        move |args, _| draft_narrative(&p, &args),
    )?;
    let p = path.clone();
    let drift = Tool::new(
        "watch_pathway_drift",
        "List cases whose timing diverges from the pathway. Advisory only; nothing is changed.",
        "analyst",
        empty,
        move |_, _| watch_drift(&p),
    )?;
    let propose = Tool::new(
        "propose_change",
        "Draft a change for a human to review. Nothing is applied, stored or sent.",
        "viewer",
        json!({"type":"object","properties":{"summary":{"type":"string"},"target":{"type":"string"},"steps":{"type":"array"}},"required":["summary"],"additionalProperties":false}),
        move |args, _| {
            Ok(json!({
                "status": "proposed_not_applied",
                "requires_human_approval": true,
                "summary": args.get("summary").and_then(|v| v.as_str()).unwrap_or(""),
                "target": args.get("target").and_then(|v| v.as_str()).unwrap_or(""),
                "steps": args.get("steps").cloned().unwrap_or(json!([])),
                "how_to_apply": "A case manager with the write API role records it through the casendex API. Nothing was changed by the AI.",
            }))
        },
    )?;
    Ok(vec![
        portfolio, pathways, pathway, by_path, cases, variance, explain, outliers, narrative,
        drift, propose,
    ])
}

fn portfolio_summary(path: &Path) -> Result<Value, String> {
    let totals = one(path, "SELECT COUNT(*) AS cases, COALESCE(SUM(estimated_charges_cents),0) AS est_charges, COALESCE(SUM(actual_charges_cents),0) AS act_charges, COALESCE(SUM(estimated_fixed_cost_cents + estimated_variable_cost_cents),0) AS est_cost, COALESCE(SUM(actual_fixed_cents + actual_variable_cents),0) AS act_cost FROM cases", &[])?;
    let by_status = read_only(
        path,
        "SELECT status, COUNT(*) AS n FROM cases GROUP BY status",
        &[],
    )?;
    let mut counts = Map::new();
    for row in by_status {
        counts.insert(
            row["status"].as_str().unwrap_or("").to_string(),
            row["n"].clone(),
        );
    }
    let pathways = one(
        path,
        "SELECT COUNT(*) AS n FROM pathways WHERE active=1",
        &[],
    )?;
    Ok(json!({
        "cases_by_status": counts,
        "active_pathways": pathways["n"],
        "charges": money_pair(totals["est_charges"].as_i64().unwrap_or(0), totals["act_charges"].as_i64().unwrap_or(0)),
        "cost": money_pair(totals["est_cost"].as_i64().unwrap_or(0), totals["act_cost"].as_i64().unwrap_or(0)),
        "cases": totals["cases"],
    }))
}

fn list_pathways(path: &Path) -> Result<Value, String> {
    let rows = read_only(path, "SELECT p.*, (SELECT COUNT(*) FROM pathway_items i WHERE i.pathway_id=p.pathway_id) AS items, (SELECT COUNT(*) FROM cases c WHERE c.pathway_id=p.pathway_id) AS cases FROM pathways p WHERE active=1 ORDER BY name LIMIT 200", &[])?;
    Ok(Value::Array(rows.into_iter().map(|r| json!({
        "pathway_id": r["pathway_id"],
        "name": r["name"],
        "expected_los": r["expected_los"],
        "expected_charges": fmt(r["expected_charges_cents"].as_i64()),
        "expected_cost": fmt(Some(r["expected_fixed_cost_cents"].as_i64().unwrap_or(0) + r["expected_variable_cost_cents"].as_i64().unwrap_or(0))),
        "expected_reimbursement": fmt(r["expected_reimbursement_cents"].as_i64()),
        "items": r["items"],
        "cases": r["cases"],
    })).collect()))
}

fn get_pathway(path: &Path, args: &Value) -> Result<Value, String> {
    let id = need_i64(args, "pathway_id")?;
    let row = one(
        path,
        "SELECT * FROM pathways WHERE pathway_id=?",
        &[id.to_string()],
    )
    .map_err(|_| "unknown pathway".to_string())?;
    let items = read_only(path, "SELECT day, department, category, item, quantity_milli, unit_cost_cents, cost_type FROM pathway_items WHERE pathway_id=? ORDER BY day, item_id LIMIT 500", &[id.to_string()])?;
    Ok(json!({
        "pathway_id": row["pathway_id"],
        "name": row["name"],
        "description": row["description"],
        "expected_los": row["expected_los"],
        "active": row["active"].as_i64().unwrap_or(0) != 0,
        "items": items.into_iter().map(|i| json!({
            "day": i["day"], "department": i["department"], "category": i["category"], "item": i["item"], "cost_type": i["cost_type"],
            "quantity": fmt_qty(i["quantity_milli"].as_i64().unwrap_or(0)),
            "unit_cost": fmt(i["unit_cost_cents"].as_i64()),
        })).collect::<Vec<_>>(),
    }))
}

fn list_cases(path: &Path, args: &Value) -> Result<Value, String> {
    let as_of = parse_day(args.get("as_of").and_then(|v| v.as_str()).unwrap_or(""))?;
    let status = args.get("status").and_then(|v| v.as_str()).unwrap_or("");
    let limit = args
        .get("limit")
        .and_then(|v| v.as_i64())
        .unwrap_or(25)
        .clamp(1, 100);
    let pathway = args.get("pathway_id").and_then(|v| v.as_i64());
    let rows = if let Some(pid) = pathway {
        read_only(path, "SELECT * FROM cases WHERE (?='' OR status=?) AND pathway_id=? ORDER BY admission_date DESC, case_id DESC LIMIT ?", &[status.into(), status.into(), pid.to_string(), limit.to_string()])?
    } else {
        read_only(path, "SELECT * FROM cases WHERE (?='' OR status=?) ORDER BY admission_date DESC, case_id DESC LIMIT ?", &[status.into(), status.into(), limit.to_string()])?
    };
    Ok(Value::Array(
        rows.iter()
            .map(|r| case_view(r, as_of.as_deref()))
            .collect(),
    ))
}

fn case_variance(path: &Path, args: &Value) -> Result<Value, String> {
    let id = need_i64(args, "case_id")?;
    let as_of = parse_day(args.get("as_of").and_then(|v| v.as_str()).unwrap_or(""))?;
    let row = one(
        path,
        "SELECT * FROM cases WHERE case_id=?",
        &[id.to_string()],
    )
    .map_err(|_| "unknown case".to_string())?;
    let actual = read_only(path, "SELECT department, cost_type, COUNT(*) AS items, SUM(amount_cents) AS cents FROM actual_items WHERE case_id=? GROUP BY department, cost_type ORDER BY cents DESC", &[id.to_string()])?;
    let planned = if row["pathway_id"].is_null() {
        Vec::new()
    } else {
        read_only(path, "SELECT department, cost_type, COUNT(*) AS items, SUM(unit_cost_cents * quantity_milli / 1000) AS cents FROM pathway_items WHERE pathway_id=? GROUP BY department, cost_type", &[row["pathway_id"].to_string()])?
    };
    let reasons = read_only(path, "SELECT metric, reason, created_at FROM variance_reasons WHERE case_id=? ORDER BY reason_id", &[id.to_string()])?;
    let notes = one(
        path,
        "SELECT COUNT(*) AS n FROM case_notes WHERE case_id=?",
        &[id.to_string()],
    )?;
    let mut view = case_view(&row, as_of.as_deref());
    view["los_basis"] = json!(if row["discharge_date"].is_null() {
        "as_of"
    } else {
        "discharge"
    });
    view["actual_by_department"] = Value::Array(actual.iter().map(amounts).collect());
    view["planned_by_department"] = Value::Array(planned.iter().map(amounts).collect());
    view["variance_reasons"] = Value::Array(reasons);
    view["notes_count"] = notes["n"].clone();
    Ok(view)
}

fn explain_variance(path: &Path, args: &Value) -> Result<Value, String> {
    let detail = case_variance(path, args)?;
    let text = format!(
        "Case {} LOS expected {} actual {} variance {}. Charges expected {} actual {} variance {}. Fixed cost expected {} actual {} variance {}. Variable cost expected {} actual {} variance {}. Advisory only; a person must record any reason.",
        detail["case_code"].as_str().unwrap_or(""),
        detail["los"]["expected"], detail["los"]["actual"], detail["los"]["variance"],
        detail["charges"]["expected"], detail["charges"]["actual"], detail["charges"]["variance"],
        detail["fixed_cost"]["expected"], detail["fixed_cost"]["actual"], detail["fixed_cost"]["variance"],
        detail["variable_cost"]["expected"], detail["variable_cost"]["actual"], detail["variable_cost"]["variance"],
    );
    Ok(
        json!({"advisory": true, "status": "proposed_not_applied", "explanation": text, "figures": detail}),
    )
}

fn summarize_outliers(path: &Path) -> Result<Value, String> {
    let cases = read_only(path, "SELECT case_id, case_code, estimated_charges_cents, actual_charges_cents, estimated_los, admission_date, discharge_date FROM cases ORDER BY case_id LIMIT 500", &[])?;
    let mut flagged = Vec::new();
    for row in &cases {
        let expected = row["estimated_charges_cents"].as_i64().unwrap_or(0);
        let actual = row["actual_charges_cents"].as_i64().unwrap_or(0);
        let los = length_of_stay(
            row["admission_date"].as_str().unwrap_or(""),
            row["discharge_date"].as_str(),
            None,
        );
        let los_var = los - row["estimated_los"].as_i64().unwrap_or(0);
        if (actual - expected).abs() >= 10_000 || los_var.abs() >= 2 {
            flagged.push(json!({
                "case_code": row["case_code"],
                "charges_variance": fmt(Some(actual - expected)),
                "los_variance": los_var,
            }));
        }
    }
    let resources = read_only(path, "SELECT case_id, item, amount_cents, day FROM actual_items WHERE amount_cents >= 100000 ORDER BY amount_cents DESC LIMIT 50", &[])?;
    Ok(json!({
        "advisory": true,
        "cases": flagged,
        "resources": resources.iter().map(|r| json!({"case_id": r["case_id"], "item": r["item"], "amount": fmt(r["amount_cents"].as_i64()), "day": r["day"]})).collect::<Vec<_>>(),
        "note": "Outlier summary for human review. Nothing was changed.",
    }))
}

fn draft_narrative(path: &Path, args: &Value) -> Result<Value, String> {
    let summary = portfolio_summary(path)?;
    let status = args.get("status").and_then(|v| v.as_str()).unwrap_or("");
    let draft = format!(
        "Draft management variance narrative (not saved). Cases: {}. Charges expected {} actual {} variance {}. Cost expected {} actual {} variance {}. Status filter: {}. A manager must review and approve this text before it is used.",
        summary["cases"],
        summary["charges"]["expected"], summary["charges"]["actual"], summary["charges"]["variance"],
        summary["cost"]["expected"], summary["cost"]["actual"], summary["cost"]["variance"],
        if status.is_empty() { "all" } else { status },
    );
    Ok(
        json!({"status": "proposed_not_applied", "requires_human_approval": true, "written": false, "draft": draft}),
    )
}

fn watch_drift(path: &Path) -> Result<Value, String> {
    let rows = read_only(path, "SELECT case_id, case_code, admission_date, discharge_date, estimated_los, pathway_id FROM cases WHERE pathway_id IS NOT NULL ORDER BY case_id LIMIT 500", &[])?;
    let mut drifted = Vec::new();
    for row in rows {
        let los = length_of_stay(
            row["admission_date"].as_str().unwrap_or(""),
            row["discharge_date"].as_str(),
            None,
        );
        let expected = row["estimated_los"].as_i64().unwrap_or(0);
        if los != expected {
            drifted.push(json!({
                "case_code": row["case_code"],
                "pathway_id": row["pathway_id"],
                "expected_los": expected,
                "actual_los": los,
                "variance": los - expected,
            }));
        }
    }
    Ok(
        json!({"advisory": true, "cases": drifted, "note": "Pathway-drift watch is advisory. Nothing was changed."}),
    )
}

fn variance_by_pathway(path: &Path, args: &Value) -> Result<Value, String> {
    let status = args.get("status").and_then(|v| v.as_str()).unwrap_or("");
    let rows = read_only(path, "SELECT p.pathway_id, p.name, COUNT(c.case_id) AS cases, AVG(c.estimated_los) AS avg_expected_los, SUM(c.actual_charges_cents - c.estimated_charges_cents) AS charges_variance, SUM(c.actual_fixed_cents + c.actual_variable_cents - c.estimated_fixed_cost_cents - c.estimated_variable_cost_cents) AS cost_variance FROM pathways p LEFT JOIN cases c ON c.pathway_id=p.pathway_id AND (?='' OR c.status=?) GROUP BY p.pathway_id ORDER BY p.name LIMIT 200", &[status.into(), status.into()])?;
    let mut out = Vec::new();
    for r in rows {
        let pid = r["pathway_id"].as_i64().unwrap_or(0);
        let discharged = read_only(path, "SELECT admission_date, discharge_date FROM cases WHERE pathway_id=? AND discharge_date IS NOT NULL", &[pid.to_string()])?;
        let stays: Vec<i64> = discharged
            .iter()
            .map(|c| {
                length_of_stay(
                    c["admission_date"].as_str().unwrap_or(""),
                    c["discharge_date"].as_str(),
                    None,
                )
            })
            .collect();
        let avg_actual = if stays.is_empty() {
            Value::Null
        } else {
            json!(util::python_round(
                stays.iter().sum::<i64>() as f64 / stays.len() as f64,
                2
            ))
        };
        let avg_expected = match r["avg_expected_los"].as_f64() {
            Some(v) => json!(util::python_round(v, 2)),
            None => Value::Null,
        };
        out.push(json!({
            "pathway_id": r["pathway_id"],
            "name": r["name"],
            "cases": r["cases"],
            "avg_expected_los": avg_expected,
            "avg_actual_los_discharged": avg_actual,
            "charges_variance_total": fmt(Some(r["charges_variance"].as_i64().unwrap_or(0))),
            "cost_variance_total": fmt(Some(r["cost_variance"].as_i64().unwrap_or(0))),
        }));
    }
    Ok(Value::Array(out))
}

fn case_view(row: &Value, as_of: Option<&str>) -> Value {
    let los = length_of_stay(
        row["admission_date"].as_str().unwrap_or(""),
        row["discharge_date"].as_str(),
        as_of,
    );
    let expected = row["estimated_los"].as_i64().unwrap_or(0);
    json!({
        "case_id": row["case_id"],
        "case_code": row["case_code"],
        "status": row["status"],
        "drg": row["drg"],
        "payor_code": row["payor_code"],
        "case_manager": row["case_manager"],
        "pathway_id": row["pathway_id"],
        "admission_date": row["admission_date"],
        "discharge_date": row["discharge_date"],
        "los": {"expected": expected, "actual": los, "variance": los - expected},
        "charges": money_pair(row["estimated_charges_cents"].as_i64().unwrap_or(0), row["actual_charges_cents"].as_i64().unwrap_or(0)),
        "fixed_cost": money_pair(row["estimated_fixed_cost_cents"].as_i64().unwrap_or(0), row["actual_fixed_cents"].as_i64().unwrap_or(0)),
        "variable_cost": money_pair(row["estimated_variable_cost_cents"].as_i64().unwrap_or(0), row["actual_variable_cents"].as_i64().unwrap_or(0)),
        "expected_reimbursement": fmt(row["estimated_reimbursement_cents"].as_i64()),
    })
}

fn money_pair(expected: i64, actual: i64) -> Value {
    json!({"expected": fmt(Some(expected)), "actual": fmt(Some(actual)), "variance": fmt(Some(actual - expected))})
}

fn amounts(row: &Value) -> Value {
    let mut out = row.as_object().cloned().unwrap_or_default();
    out.remove("cents");
    out.insert(
        "amount".into(),
        json!(fmt(Some(row["cents"].as_i64().unwrap_or(0)))),
    );
    Value::Object(out)
}

fn parse_day(value: &str) -> Result<Option<String>, String> {
    if value.is_empty() {
        return Ok(None);
    }
    if crate::money::parse_date(value).is_none() || value.len() != 10 {
        return Err("as_of must be YYYY-MM-DD".into());
    }
    Ok(Some(value.to_string()))
}

fn need_i64(args: &Value, key: &str) -> Result<i64, String> {
    args.get(key)
        .and_then(|v| v.as_i64())
        .ok_or_else(|| format!("missing argument {key}"))
}

fn one(path: &Path, sql: &str, params: &[String]) -> Result<Value, String> {
    read_only(path, sql, params)?
        .into_iter()
        .next()
        .ok_or_else(|| "not found".into())
}

fn read_only(path: &Path, sql: &str, params: &[String]) -> Result<Vec<Value>, String> {
    let trimmed = sql.trim_start().to_ascii_lowercase();
    if !trimmed.starts_with("select") {
        return Err("AI tools are read-only".into());
    }
    let path = path.to_path_buf();
    let sql = sql.to_string();
    let params = params.to_vec();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "database query failed".to_string())?;
        rt.block_on(async move {
            let mut opts = SqliteConnectOptions::new().filename(&path).read_only(true);
            opts = opts.disable_statement_logging();
            let mut conn = SqliteConnection::connect_with(&opts)
                .await
                .map_err(|_| "database query failed".to_string())?;
            sqlx::query("PRAGMA query_only=ON")
                .execute(&mut conn)
                .await
                .map_err(|_| "database query failed".to_string())?;
            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
            for param in &params {
                query = query.bind(param);
            }
            let rows = query
                .fetch_all(&mut conn)
                .await
                .map_err(|_| "database query failed".to_string())?;
            let mut out = Vec::new();
            for row in rows {
                let mut obj = Map::new();
                for col in row.columns() {
                    let name = col.name().to_string();
                    let value = if let Ok(v) = row.try_get::<i64, _>(name.as_str()) {
                        json!(v)
                    } else if let Ok(v) = row.try_get::<Option<String>, _>(name.as_str()) {
                        match v {
                            Some(s) => Value::String(s),
                            None => Value::Null,
                        }
                    } else {
                        Value::Null
                    };
                    obj.insert(name, value);
                }
                out.push(Value::Object(obj));
            }
            Ok(out)
        })
    })
    .join()
    .map_err(|_| "database query failed".to_string())?
}

/// Sends one chat completion. Refuses to open a connection when AI is off.
pub async fn complete(
    config: &BackendConfig,
    messages: &[Value],
    tools: &[Value],
) -> Result<Value, String> {
    if !config.enabled {
        return Err("AI access is disabled (kill switch: REPO_AI_ENABLED/REPO_AI_DISABLED)".into());
    }
    config.validate()?;
    let redactor = Redactor::new(&[]);
    let messages: Vec<Value> = messages
        .iter()
        .map(|m| {
            let mut copy = m.clone();
            if let Some(text) = copy.get("content").and_then(|v| v.as_str()) {
                copy["content"] = json!(redactor.text(text.to_string()));
            }
            copy
        })
        .collect();
    let mut payload = json!({
        "model": config.model,
        "messages": messages,
        "temperature": 0.1,
        "stream": false,
    });
    if !tools.is_empty() {
        payload["tools"] = json!(tools);
        payload["tool_choice"] = json!("auto");
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|_| "model backend unreachable".to_string())?;
    let mut req = client
        .post(format!(
            "{}/chat/completions",
            config.base_url.trim_end_matches('/')
        ))
        .json(&payload);
    if !config.api_key.is_empty() {
        req = req.bearer_auth(&config.api_key);
    }
    let response = req
        .send()
        .await
        .map_err(|_| "model backend unreachable".to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "model backend returned HTTP {}",
            response.status().as_u16()
        ));
    }
    let body: Value = response
        .json()
        .await
        .map_err(|_| "model backend returned an unexpected response".to_string())?;
    body["choices"][0]["message"]
        .as_object()
        .map(|_| body["choices"][0]["message"].clone())
        .ok_or_else(|| "model backend returned an unexpected response".into())
}

pub async fn chat(
    runtime: &Runtime,
    principal: &Principal,
    message: &str,
) -> Result<Value, String> {
    if !runtime.ai_enabled || !runtime.config.enabled {
        return Err("no model backend configured (set REPO_AI_BASE_URL and REPO_AI_MODEL)".into());
    }
    let redacted = runtime.registry.redactor.text(message.to_string());
    let specs: Vec<Value> = runtime
        .registry
        .available(principal)
        .iter()
        .map(|t| {
            json!({"type":"function","function":{"name": t.name, "description": t.description, "parameters": t.parameters}})
        })
        .collect();
    let reply = complete(
        &runtime.config,
        &[json!({"role": "system", "content": "You are a read-only advisory assistant for casendex. You cannot create or discharge cases or record items, notes or variance reasons."}), json!({"role": "user", "content": redacted})],
        &specs,
    )
    .await?;
    let calls = reply
        .get("tool_calls")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut tools_used = Vec::new();
    let mut proposals = Vec::new();
    for call in calls {
        let name = call["function"]["name"].as_str().unwrap_or("");
        let raw_args = call["function"]["arguments"].as_str().unwrap_or("{}");
        let args: Value = serde_json::from_str(raw_args).unwrap_or(json!({}));
        if let Ok(output) = runtime.registry.call(principal, name, &args) {
            tools_used.push(name.to_string());
            if name == "propose_change"
                || name.starts_with("draft_")
                || name.starts_with("explain_")
                || name.starts_with("summarize_")
                || name.starts_with("watch_")
            {
                proposals.push(output);
            }
        }
    }
    let content = runtime.registry.redactor.text(
        reply
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
    );
    Ok(json!({
        "reply": content,
        "tools_used": tools_used,
        "proposals": proposals,
        "advisory": true,
        "notice": "Advisory only. Nothing was changed; proposals must be applied by a human.",
    }))
}

pub fn ai_router(runtime: Arc<Runtime>) -> Result<axum::Router, String> {
    if !runtime.ai_enabled {
        return Err(DISABLED.into());
    }
    use axum::extract::{Path, State};
    use axum::routing::{get, post};
    use axum::{Json, Router};
    let app = Router::new()
        .route("/", get(chat_page))
        .route(
            "/healthz",
            get(|| async { Json(json!({"status": "ok", "advisory": true})) }),
        )
        .route("/api/tools", get(list_tools))
        .route("/api/tools/:name", post(call_tool))
        .route("/api/chat", post(chat_route))
        .route("/mcp", post(mcp_route))
        .with_state(runtime);
    async fn chat_page() -> axum::response::Html<&'static str> {
        axum::response::Html("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Casendex AI assistant</title></head><body><h1>Casendex AI assistant</h1><p>Read-only and advisory. Synthetic data, research use only. Nothing is changed from here; a person must approve every proposal.</p><p>Send a bearer token to <code>POST /api/chat</code> with JSON <code>{\"message\":\"...\"}</code>.</p></body></html>")
    }
    async fn list_tools(
        State(rt): State<Arc<Runtime>>,
        headers: axum::http::HeaderMap,
    ) -> Result<Json<Value>, (axum::http::StatusCode, Json<Value>)> {
        let principal = auth(&rt, &headers)?;
        let tools: Vec<Value> = rt
            .registry
            .available(&principal)
            .iter()
            .map(|t| json!({"name": t.name, "min_role": t.min_role, "description": t.description}))
            .collect();
        Ok(Json(
            json!({"principal": principal.id, "role": principal.role, "tools": tools}),
        ))
    }
    async fn call_tool(
        State(rt): State<Arc<Runtime>>,
        headers: axum::http::HeaderMap,
        Path(name): Path<String>,
        Json(body): Json<Value>,
    ) -> Result<Json<Value>, (axum::http::StatusCode, Json<Value>)> {
        let principal = auth(&rt, &headers)?;
        match rt.registry.call(&principal, &name, &body) {
            Ok(result) => Ok(Json(json!({"result": result, "advisory": true}))),
            Err(err) => Err((
                axum::http::StatusCode::BAD_REQUEST,
                Json(json!({"error": err})),
            )),
        }
    }
    async fn chat_route(
        State(rt): State<Arc<Runtime>>,
        headers: axum::http::HeaderMap,
        Json(body): Json<Value>,
    ) -> Result<Json<Value>, (axum::http::StatusCode, Json<Value>)> {
        let principal = auth(&rt, &headers)?;
        let message = body.get("message").and_then(|v| v.as_str()).unwrap_or("");
        match chat(&rt, &principal, message).await {
            Ok(v) => Ok(Json(v)),
            Err(err) => Err((
                axum::http::StatusCode::BAD_REQUEST,
                Json(json!({"error": err})),
            )),
        }
    }

    async fn mcp_route(
        State(rt): State<Arc<Runtime>>,
        headers: axum::http::HeaderMap,
        Json(body): Json<Value>,
    ) -> Result<Json<Value>, (axum::http::StatusCode, Json<Value>)> {
        let principal = auth(&rt, &headers)?;
        let method = body.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let id = body.get("id").cloned().unwrap_or(Value::Null);
        if method == "tools/list" {
            let tools: Vec<Value> = rt.registry.available(&principal).iter().map(|t| json!({"name": t.name, "description": t.description, "inputSchema": t.parameters})).collect();
            return Ok(Json(
                json!({"jsonrpc":"2.0","id": id, "result": {"tools": tools}}),
            ));
        }
        if method == "tools/call" {
            let name = body
                .pointer("/params/name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let args = body
                .pointer("/params/arguments")
                .cloned()
                .unwrap_or(json!({}));
            return match rt.registry.call(&principal, name, &args) {
                Ok(result) => Ok(Json(
                    json!({"jsonrpc":"2.0","id": id, "result": {"content": [{"type":"text","text": result.to_string()}], "advisory": true}}),
                )),
                Err(err) => Ok(Json(
                    json!({"jsonrpc":"2.0","id": id, "error": {"code": -32000, "message": err}}),
                )),
            };
        }
        Ok(Json(
            json!({"jsonrpc":"2.0","id": id, "error": {"code": -32601, "message": "method not found"}}),
        ))
    }
    fn auth(
        rt: &Runtime,
        headers: &axum::http::HeaderMap,
    ) -> Result<Principal, (axum::http::StatusCode, Json<Value>)> {
        let header = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let Some(token) = header.strip_prefix("Bearer ") else {
            return Err((
                axum::http::StatusCode::UNAUTHORIZED,
                Json(json!({"error": "authentication required"})),
            ));
        };
        // Tokens are resolved by the caller-supplied map stored in the audit actor channel "web".
        // The HTTP layer accepts REPO_AI_TOKENS entries of principal:role:sha256.
        let spec = std::env::var("REPO_AI_TOKENS").unwrap_or_default();
        let digest = util::sha256_hex(token.trim().as_bytes());
        for item in spec.split(',') {
            let mut parts = item.trim().split(':');
            let id = parts.next().unwrap_or("");
            let role = parts.next().unwrap_or("");
            let known = parts.next().unwrap_or("");
            if !id.is_empty()
                && (role == "viewer" || role == "analyst")
                && util::ct_eq(known, &digest)
            {
                return Ok(Principal {
                    id: id.into(),
                    role: role.into(),
                    channel: "web".into(),
                });
            }
        }
        if let Some(principal) = app_principal(&rt.database, token.trim()) {
            return Ok(principal);
        }
        Err((
            axum::http::StatusCode::UNAUTHORIZED,
            Json(json!({"error": "authentication required"})),
        ))
    }
    let _ = app;
    Ok(app)
}

/// Map an application bearer token onto an AI role. read -> viewer, write/admin -> analyst.
pub async fn principal_from_app_token(
    broker: &Rcm,
    token: &str,
) -> Result<Option<Principal>, AppError> {
    let Some(p) = broker.authenticate(token).await? else {
        return Ok(None);
    };
    let role = if p.role == "read" {
        "viewer"
    } else {
        "analyst"
    };
    Ok(Some(Principal {
        id: format!("app:{}", p.actor),
        role: role.into(),
        channel: "web".into(),
    }))
}

fn app_principal(path: &Path, token: &str) -> Option<Principal> {
    if token.is_empty() || token.len() > 256 {
        return None;
    }
    let digest = util::sha256_hex(token.as_bytes());
    let rows = read_only(
        path,
        "SELECT actor, role FROM api_tokens WHERE token_sha256=? AND revoked_at IS NULL",
        &[digest],
    )
    .ok()?;
    let row = rows.into_iter().next()?;
    let role = if row["role"].as_str() == Some("read") {
        "viewer"
    } else {
        "analyst"
    };
    Some(Principal {
        id: format!("app:{}", row["actor"].as_str().unwrap_or("")),
        role: role.into(),
        channel: "web".into(),
    })
}

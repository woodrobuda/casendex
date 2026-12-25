// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqliteRow};
use sqlx::{Column, ConnectOptions, Connection, Row, SqliteConnection};

use crate::error::{db_err, AppError};
use crate::money::{self, fmt, fmt_qty, line_cents, to_cents, to_milli};
use crate::util::{self, Clock};

pub const ROLES: &[&str] = &["read", "write", "admin"];
pub const CASE_STATUSES: &[&str] = &["open", "discharged", "closed"];
pub const VARIANCE_METRICS: &[&str] = &[
    "los",
    "charges",
    "fixed_cost",
    "variable_cost",
    "reimbursement",
    "resource",
];
const ESTIMATES: &[&str] = &["charges", "fixed_cost", "variable_cost", "reimbursement"];
const COST_TYPES: &[(&str, &str)] = &[
    ("fixed", "actual_fixed_cents"),
    ("variable", "actual_variable_cents"),
    ("charge", "actual_charges_cents"),
];

const CORE_SQL: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS api_tokens (
        token_id INTEGER PRIMARY KEY AUTOINCREMENT,
        actor TEXT NOT NULL,
        role TEXT NOT NULL CHECK(role IN ('read','write','admin')),
        token_sha256 TEXT NOT NULL UNIQUE,
        created_at TEXT NOT NULL,
        revoked_at TEXT)",
    "CREATE TABLE IF NOT EXISTS audit_log (
        event_id INTEGER PRIMARY KEY AUTOINCREMENT,
        actor TEXT NOT NULL,
        action TEXT NOT NULL,
        entity_type TEXT NOT NULL,
        entity_id TEXT,
        details TEXT NOT NULL DEFAULT '{}',
        created_at TEXT NOT NULL)",
    "CREATE INDEX IF NOT EXISTS ix_audit_entity ON audit_log(entity_type, entity_id)",
];

const APP_SQL: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS pathways(
        pathway_id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE,
        description TEXT NOT NULL DEFAULT '', expected_los INTEGER NOT NULL DEFAULT 0,
        expected_charges_cents INTEGER NOT NULL DEFAULT 0,
        expected_fixed_cost_cents INTEGER NOT NULL DEFAULT 0,
        expected_variable_cost_cents INTEGER NOT NULL DEFAULT 0,
        expected_reimbursement_cents INTEGER NOT NULL DEFAULT 0,
        active INTEGER NOT NULL DEFAULT 1, created_at TEXT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS pathway_items(
        item_id INTEGER PRIMARY KEY, pathway_id INTEGER NOT NULL REFERENCES pathways(pathway_id),
        day INTEGER NOT NULL, department TEXT NOT NULL DEFAULT '', category TEXT NOT NULL DEFAULT '',
        item TEXT NOT NULL, quantity_milli INTEGER NOT NULL DEFAULT 1000,
        unit_cost_cents INTEGER NOT NULL DEFAULT 0, cost_type TEXT NOT NULL DEFAULT 'variable')",
    "CREATE TABLE IF NOT EXISTS cases(
        case_id INTEGER PRIMARY KEY, case_code TEXT NOT NULL UNIQUE,
        patient_code TEXT NOT NULL DEFAULT '', first_name TEXT NOT NULL DEFAULT '',
        last_name TEXT NOT NULL DEFAULT '', admission_date TEXT NOT NULL,
        discharge_date TEXT, drg INTEGER, payor_code TEXT NOT NULL DEFAULT '',
        case_manager TEXT NOT NULL DEFAULT '', pathway_id INTEGER REFERENCES pathways(pathway_id),
        estimated_los INTEGER NOT NULL DEFAULT 0,
        estimated_charges_cents INTEGER NOT NULL DEFAULT 0,
        estimated_fixed_cost_cents INTEGER NOT NULL DEFAULT 0,
        estimated_variable_cost_cents INTEGER NOT NULL DEFAULT 0,
        estimated_reimbursement_cents INTEGER NOT NULL DEFAULT 0,
        actual_charges_cents INTEGER NOT NULL DEFAULT 0,
        actual_fixed_cents INTEGER NOT NULL DEFAULT 0,
        actual_variable_cents INTEGER NOT NULL DEFAULT 0,
        chief_complaint TEXT NOT NULL DEFAULT '', location TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL DEFAULT 'open', created_at TEXT NOT NULL, updated_at TEXT NOT NULL)",
    "CREATE INDEX IF NOT EXISTS ix_cases_admit ON cases(admission_date)",
    "CREATE INDEX IF NOT EXISTS ix_cases_manager ON cases(case_manager, status)",
    "CREATE TABLE IF NOT EXISTS actual_items(
        item_id INTEGER PRIMARY KEY, case_id INTEGER NOT NULL REFERENCES cases(case_id) ON DELETE CASCADE,
        service_date TEXT, day INTEGER NOT NULL DEFAULT 0, department TEXT NOT NULL DEFAULT '',
        category TEXT NOT NULL DEFAULT '', item TEXT NOT NULL, quantity_milli INTEGER NOT NULL DEFAULT 1000,
        unit_cost_cents INTEGER NOT NULL DEFAULT 0, amount_cents INTEGER NOT NULL DEFAULT 0,
        cost_type TEXT NOT NULL DEFAULT 'variable', recorded_by TEXT NOT NULL, created_at TEXT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS case_notes(
        note_id INTEGER PRIMARY KEY, case_id INTEGER NOT NULL REFERENCES cases(case_id) ON DELETE CASCADE,
        author TEXT NOT NULL, note TEXT NOT NULL, created_at TEXT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS variance_reasons(
        reason_id INTEGER PRIMARY KEY, case_id INTEGER NOT NULL REFERENCES cases(case_id) ON DELETE CASCADE,
        metric TEXT NOT NULL, reason TEXT NOT NULL, author TEXT NOT NULL, created_at TEXT NOT NULL)",
];

#[derive(Clone, Debug)]
pub struct Principal {
    pub actor: String,
    pub role: String,
    pub token_id: i64,
}

impl Principal {
    pub fn has(&self, role: &str) -> bool {
        let have = ROLES.iter().position(|r| *r == self.role).unwrap_or(0);
        let need = ROLES.iter().position(|r| *r == role).unwrap_or(usize::MAX);
        have >= need
    }

    pub fn require(&self, role: &str) -> Result<(), AppError> {
        if self.has(role) {
            Ok(())
        } else {
            Err(AppError::forbid(format!("role '{role}' required")))
        }
    }
}

#[derive(Clone)]
pub struct Rcm {
    path: PathBuf,
    clock: Clock,
}

impl Rcm {
    pub async fn open(database: impl AsRef<Path>, clock: Clock) -> Result<Self, AppError> {
        let store = Self {
            path: database.as_ref().to_path_buf(),
            clock,
        };
        let mut conn = store.connect(true).await?;
        for sql in CORE_SQL.iter().chain(APP_SQL.iter()) {
            sqlx::query(*sql).execute(&mut conn).await.map_err(db_err)?;
        }
        Ok(store)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    async fn connect(&self, create: bool) -> Result<SqliteConnection, AppError> {
        let mut opts = SqliteConnectOptions::new()
            .filename(&self.path)
            .create_if_missing(create)
            .foreign_keys(true)
            .busy_timeout(std::time::Duration::from_secs(20));
        opts = opts.disable_statement_logging();
        SqliteConnection::connect_with(&opts)
            .await
            .map_err(|_| AppError::Msg("unable to open database".into()))
    }

    fn now(&self) -> String {
        self.clock.now()
    }

    pub async fn create_token(&self, actor: &str, role: &str) -> Result<String, AppError> {
        if !actor_ok(actor) {
            return Err(AppError::bad(
                "actor must be 1-64 characters of A-Z a-z 0-9 . _ @ -",
            ));
        }
        if !ROLES.contains(&role) {
            return Err(AppError::bad(format!(
                "role must be one of {}",
                ROLES.join(", ")
            )));
        }
        let token = util::token_urlsafe(32);
        let digest = util::sha256_hex(token.as_bytes());
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        let res = sqlx::query(
            "INSERT INTO api_tokens(actor,role,token_sha256,created_at) VALUES(?,?,?,?)",
        )
        .bind(actor)
        .bind(role)
        .bind(&digest)
        .bind(self.now())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let id = res.last_insert_rowid();
        self.audit(
            &mut tx,
            "cli",
            "create_token",
            "api_token",
            Some(id.to_string()),
            json!({"actor": actor, "role": role}),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        Ok(token)
    }

    pub async fn revoke_token(&self, token_id: i64) -> Result<(), AppError> {
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        let res = sqlx::query(
            "UPDATE api_tokens SET revoked_at=? WHERE token_id=? AND revoked_at IS NULL",
        )
        .bind(self.now())
        .bind(token_id)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        if res.rows_affected() == 0 {
            return Err(AppError::missing(format!("no active token {token_id}")));
        }
        self.audit(
            &mut tx,
            "cli",
            "revoke_token",
            "api_token",
            Some(token_id.to_string()),
            json!({}),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    pub async fn list_tokens(&self) -> Result<Vec<Value>, AppError> {
        let mut conn = self.connect(true).await?;
        let rows = sqlx::query(
            "SELECT token_id,actor,role,created_at,revoked_at FROM api_tokens ORDER BY token_id",
        )
        .fetch_all(&mut conn)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_json).collect())
    }

    pub async fn authenticate(&self, token: &str) -> Result<Option<Principal>, AppError> {
        if token.is_empty() || token.len() > 256 {
            return Ok(None);
        }
        let digest = util::sha256_hex(token.as_bytes());
        let mut conn = self.connect(true).await?;
        let row = sqlx::query(
            "SELECT token_id,actor,role FROM api_tokens WHERE token_sha256=? AND revoked_at IS NULL",
        )
        .bind(digest)
        .fetch_optional(&mut conn)
        .await
        .map_err(db_err)?;
        Ok(row.map(|r| Principal {
            actor: r.get("actor"),
            role: r.get("role"),
            token_id: r.get("token_id"),
        }))
    }

    pub async fn token_active(&self, token_id: i64, role: &str) -> Result<bool, AppError> {
        let mut conn = self.connect(true).await?;
        let row =
            sqlx::query("SELECT role FROM api_tokens WHERE token_id=? AND revoked_at IS NULL")
                .bind(token_id)
                .fetch_optional(&mut conn)
                .await
                .map_err(db_err)?;
        Ok(row
            .and_then(|r| r.try_get::<String, _>("role").ok())
            .as_deref()
            == Some(role))
    }

    async fn audit(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        actor: &str,
        action: &str,
        entity_type: &str,
        entity_id: Option<String>,
        details: Value,
    ) -> Result<(), AppError> {
        let clean = util::sort_keys(&util::scrub(&details));
        let text = util::py_dumps(&clean);
        sqlx::query(
            "INSERT INTO audit_log(actor,action,entity_type,entity_id,details,created_at) VALUES(?,?,?,?,?,?)",
        )
        .bind(actor)
        .bind(action)
        .bind(entity_type)
        .bind(entity_id)
        .bind(text)
        .bind(self.now())
        .execute(&mut **tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn audit_events(
        &self,
        entity_type: Option<&str>,
        entity_id: Option<&str>,
        limit: i64,
    ) -> Result<Vec<Value>, AppError> {
        if !(1..=1000).contains(&limit) {
            return Err(AppError::bad("limit must be >= 1"));
        }
        let mut conn = self.connect(true).await?;
        let rows = match (entity_type, entity_id) {
            (Some(t), Some(id)) => {
                sqlx::query(
                    "SELECT * FROM audit_log WHERE entity_type=? AND entity_id=? ORDER BY event_id DESC LIMIT ?",
                )
                .bind(t)
                .bind(id)
                .bind(limit)
                .fetch_all(&mut conn)
                .await
            }
            (Some(t), None) => {
                sqlx::query(
                    "SELECT * FROM audit_log WHERE entity_type=? ORDER BY event_id DESC LIMIT ?",
                )
                .bind(t)
                .bind(limit)
                .fetch_all(&mut conn)
                .await
            }
            _ => {
                sqlx::query("SELECT * FROM audit_log ORDER BY event_id DESC LIMIT ?")
                    .bind(limit)
                    .fetch_all(&mut conn)
                    .await
            }
        }
        .map_err(db_err)?;
        Ok(rows.iter().map(audit_json).collect())
    }

    pub async fn create_pathway(&self, data: &Value, actor: &str) -> Result<Value, AppError> {
        let name = util::parse_text(field(data, "name"), "name", 120, true)?;
        let los = util::parse_int(
            &field_or(data, "expected_los", json!(0)),
            "expected_los",
            Some(0),
            Some(3650),
        )?;
        let mut money_vals = Vec::new();
        for key in ESTIMATES {
            money_vals.push(to_cents(
                &field_or(data, &format!("expected_{key}"), json!(0)),
                &format!("expected_{key}"),
            )?);
        }
        let items = data.get("items").cloned().unwrap_or(json!([]));
        let Some(list) = items.as_array() else {
            return Err(AppError::bad("items must be a list of at most 500 objects"));
        };
        if list.len() > 500 {
            return Err(AppError::bad("items must be a list of at most 500 objects"));
        }
        let mut clean_items = Vec::new();
        for item in list {
            clean_items.push(clean_item(item)?);
        }
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        let res = sqlx::query(
            "INSERT INTO pathways(name,description,expected_los,expected_charges_cents,expected_fixed_cost_cents,expected_variable_cost_cents,expected_reimbursement_cents,created_at) VALUES(?,?,?,?,?,?,?,?)",
        )
        .bind(&name)
        .bind(util::parse_text(field(data, "description"), "description", 2000, false)?)
        .bind(los)
        .bind(money_vals[0])
        .bind(money_vals[1])
        .bind(money_vals[2])
        .bind(money_vals[3])
        .bind(self.now())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let pid = res.last_insert_rowid();
        for item in &clean_items {
            sqlx::query(
                "INSERT INTO pathway_items(pathway_id,day,department,category,item,quantity_milli,unit_cost_cents,cost_type) VALUES(?,?,?,?,?,?,?,?)",
            )
            .bind(pid)
            .bind(item.day)
            .bind(&item.department)
            .bind(&item.category)
            .bind(&item.item)
            .bind(item.quantity_milli)
            .bind(item.unit_cost_cents)
            .bind(&item.cost_type)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }
        self.audit(
            &mut tx,
            actor,
            "create_pathway",
            "pathway",
            Some(pid.to_string()),
            json!({"items": clean_items.len()}),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        drop(conn);
        self.get_pathway(pid, actor).await
    }

    pub async fn get_pathway(&self, pathway_id: i64, actor: &str) -> Result<Value, AppError> {
        let mut conn = self.connect(true).await?;
        let row = sqlx::query("SELECT * FROM pathways WHERE pathway_id=?")
            .bind(pathway_id)
            .fetch_optional(&mut conn)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            return Err(AppError::missing(format!("Unknown pathway {pathway_id}")));
        };
        let items =
            sqlx::query("SELECT * FROM pathway_items WHERE pathway_id=? ORDER BY day, item_id")
                .bind(pathway_id)
                .fetch_all(&mut conn)
                .await
                .map_err(db_err)?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        self.audit(
            &mut tx,
            actor,
            "read_pathway",
            "pathway",
            Some(pathway_id.to_string()),
            json!({}),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        let mut view = money_view(&row_json(&row));
        view["items"] = Value::Array(items.iter().map(|r| money_view(&row_json(r))).collect());
        Ok(view)
    }

    pub async fn list_pathways(&self, actor: &str) -> Result<Vec<Value>, AppError> {
        let mut conn = self.connect(true).await?;
        let rows = sqlx::query("SELECT * FROM pathways WHERE active=1 ORDER BY name")
            .fetch_all(&mut conn)
            .await
            .map_err(db_err)?;
        let out: Vec<Value> = rows.iter().map(|r| money_view(&row_json(r))).collect();
        let mut tx = conn.begin().await.map_err(db_err)?;
        self.audit(
            &mut tx,
            actor,
            "list_pathways",
            "pathway",
            None,
            json!({"results": out.len()}),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        Ok(out)
    }

    pub async fn create_case(&self, data: &Value, actor: &str) -> Result<Value, AppError> {
        let code = util::parse_text(field(data, "case_code"), "case_code", 64, true)?;
        if data.get("admission_date").is_none() {
            return Err(AppError::bad("admission_date is required"));
        }
        let admit = money::require_date(field(data, "admission_date"), "admission_date")?;
        let discharge = match data.get("discharge_date") {
            Some(v) if !is_blank(v) => Some(money::require_date(v, "discharge_date")?),
            _ => None,
        };
        if let Some(day) = &discharge {
            if day < &admit {
                return Err(AppError::bad(
                    "discharge_date cannot precede admission_date",
                ));
            }
        }
        let status_raw = data.get("status").cloned().unwrap_or(Value::Null);
        let status_default = if discharge.is_some() {
            "discharged"
        } else {
            "open"
        };
        let status = if is_blank(&status_raw) {
            status_default.to_string()
        } else {
            util::parse_text(&status_raw, "status", 20, false)?
        };
        if !CASE_STATUSES.contains(&status.as_str()) {
            return Err(AppError::bad("status must be open, discharged or closed"));
        }
        let drg = match data.get("drg") {
            Some(v) if !is_blank(v) => Some(util::parse_int(v, "drg", Some(0), Some(9999))?),
            _ => None,
        };
        let pathway_id = match data.get("pathway_id") {
            Some(v) if truthy(v) => Some(util::parse_int(v, "pathway_id", Some(1), None)?),
            _ => None,
        };
        let mut est = [0i64; 4];
        for (i, key) in ESTIMATES.iter().enumerate() {
            est[i] = to_cents(
                &field_or(data, &format!("estimated_{key}"), json!(0)),
                &format!("estimated_{key}"),
            )?;
        }
        let mut est_los = util::parse_int(
            &field_or(data, "estimated_los", json!(0)),
            "estimated_los",
            Some(0),
            Some(3650),
        )?;
        let now = self.now();
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        if let Some(pid) = pathway_id {
            let pathway = sqlx::query("SELECT * FROM pathways WHERE pathway_id=? AND active=1")
                .bind(pid)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db_err)?;
            let Some(pathway) = pathway else {
                return Err(AppError::bad(
                    "pathway_id does not identify an active pathway",
                ));
            };
            if data.get("estimated_los").is_none() {
                est_los = pathway.get("expected_los");
            }
            for (i, key) in ESTIMATES.iter().enumerate() {
                if data.get(format!("estimated_{key}")).is_none() {
                    est[i] = pathway.get(format!("expected_{key}_cents").as_str());
                }
            }
        }
        let res = sqlx::query(
            "INSERT INTO cases(case_code,patient_code,first_name,last_name,admission_date,discharge_date,drg,payor_code,case_manager,pathway_id,estimated_los,estimated_charges_cents,estimated_fixed_cost_cents,estimated_variable_cost_cents,estimated_reimbursement_cents,chief_complaint,location,status,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        )
        .bind(&code)
        .bind(util::parse_text(field(data, "patient_code"), "patient_code", 64, false)?)
        .bind(util::parse_text(field(data, "first_name"), "first_name", 80, false)?)
        .bind(util::parse_text(field(data, "last_name"), "last_name", 80, false)?)
        .bind(&admit)
        .bind(discharge.as_deref())
        .bind(drg)
        .bind(util::parse_text(field(data, "payor_code"), "payor_code", 32, false)?)
        .bind(util::parse_text(field(data, "case_manager"), "case_manager", 64, false)?)
        .bind(pathway_id)
        .bind(est_los)
        .bind(est[0])
        .bind(est[1])
        .bind(est[2])
        .bind(est[3])
        .bind(util::parse_text(field(data, "chief_complaint"), "chief_complaint", 500, false)?)
        .bind(util::parse_text(field(data, "location"), "location", 80, false)?)
        .bind(&status)
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let case_id = res.last_insert_rowid();
        self.audit(
            &mut tx,
            actor,
            "create_case",
            "case",
            Some(case_id.to_string()),
            json!({"pathway_id": pathway_id}),
        )
        .await?;
        let row = sqlx::query("SELECT * FROM cases WHERE case_id=?")
            .bind(case_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(money_view(&row_json(&row)))
    }

    pub async fn get_case(&self, case_id: i64, actor: &str) -> Result<Value, AppError> {
        let mut conn = self.connect(true).await?;
        let row = load_case(&mut conn, case_id).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        self.audit(
            &mut tx,
            actor,
            "read_case",
            "case",
            Some(case_id.to_string()),
            json!({}),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        Ok(money_view(&row))
    }

    pub async fn discharge(
        &self,
        case_id: i64,
        discharge_date: &Value,
        actor: &str,
    ) -> Result<Value, AppError> {
        let day = money::require_date(discharge_date, "discharge_date")?;
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        let case = load_case_tx(&mut tx, case_id).await?;
        let admit = case["admission_date"].as_str().unwrap_or("");
        if day.as_str() < admit {
            return Err(AppError::bad(
                "discharge_date cannot precede admission_date",
            ));
        }
        sqlx::query(
            "UPDATE cases SET discharge_date=?, status='discharged', updated_at=? WHERE case_id=?",
        )
        .bind(&day)
        .bind(self.now())
        .bind(case_id)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        self.audit(
            &mut tx,
            actor,
            "discharge_case",
            "case",
            Some(case_id.to_string()),
            json!({}),
        )
        .await?;
        let row = sqlx::query("SELECT * FROM cases WHERE case_id=?")
            .bind(case_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(money_view(&row_json(&row)))
    }

    pub async fn list_cases(
        &self,
        actor: &str,
        status: Option<&str>,
        case_manager: Option<&str>,
        limit: &Value,
    ) -> Result<Vec<Value>, AppError> {
        let limit = util::parse_int(limit, "limit", Some(1), Some(1000))?;
        if let Some(status) = status {
            if !status.is_empty() && !CASE_STATUSES.contains(&status) {
                return Err(AppError::bad("status must be open, discharged or closed"));
            }
        }
        let status = status.unwrap_or("");
        let manager = case_manager.unwrap_or("");
        let mut conn = self.connect(true).await?;
        let rows = sqlx::query(
            "SELECT * FROM cases WHERE (?='' OR status=?) AND (?='' OR case_manager=?) ORDER BY admission_date DESC, case_id DESC LIMIT ?",
        )
        .bind(status)
        .bind(status)
        .bind(manager)
        .bind(manager)
        .bind(limit)
        .fetch_all(&mut conn)
        .await
        .map_err(db_err)?;
        let out: Vec<Value> = rows.iter().map(|r| money_view(&row_json(r))).collect();
        let mut tx = conn.begin().await.map_err(db_err)?;
        self.audit(
            &mut tx,
            actor,
            "list_cases",
            "case",
            None,
            json!({"results": out.len()}),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        Ok(out)
    }

    pub async fn add_actual(
        &self,
        case_id: i64,
        item: &Value,
        actor: &str,
    ) -> Result<Value, AppError> {
        let clean = clean_item(item)?;
        let service_date = match item.get("service_date") {
            Some(v) if !is_blank(v) => Some(money::require_date(v, "service_date")?),
            _ => None,
        };
        let amount = line_cents(clean.quantity_milli, clean.unit_cost_cents);
        let column = COST_TYPES
            .iter()
            .find(|(k, _)| *k == clean.cost_type)
            .map(|(_, c)| *c)
            .unwrap_or("actual_variable_cents");
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        load_case_tx(&mut tx, case_id).await?;
        let res = sqlx::query(
            "INSERT INTO actual_items(case_id,service_date,day,department,category,item,quantity_milli,unit_cost_cents,amount_cents,cost_type,recorded_by,created_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",
        )
        .bind(case_id)
        .bind(service_date.as_deref())
        .bind(clean.day)
        .bind(&clean.department)
        .bind(&clean.category)
        .bind(&clean.item)
        .bind(clean.quantity_milli)
        .bind(clean.unit_cost_cents)
        .bind(amount)
        .bind(&clean.cost_type)
        .bind(actor)
        .bind(self.now())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let item_id = res.last_insert_rowid();
        let sql = match column {
            "actual_fixed_cents" => {
                "UPDATE cases SET actual_fixed_cents=actual_fixed_cents+?, updated_at=? WHERE case_id=?"
            }
            "actual_charges_cents" => {
                "UPDATE cases SET actual_charges_cents=actual_charges_cents+?, updated_at=? WHERE case_id=?"
            }
            _ => {
                "UPDATE cases SET actual_variable_cents=actual_variable_cents+?, updated_at=? WHERE case_id=?"
            }
        };
        sqlx::query(sql)
            .bind(amount)
            .bind(self.now())
            .bind(case_id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        self.audit(
            &mut tx,
            actor,
            "add_actual_item",
            "case",
            Some(case_id.to_string()),
            json!({"item_id": item_id, "amount_cents": amount}),
        )
        .await?;
        let row = sqlx::query("SELECT * FROM actual_items WHERE item_id=?")
            .bind(item_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(money_view(&row_json(&row)))
    }

    pub async fn add_note(
        &self,
        case_id: i64,
        note: &Value,
        actor: &str,
    ) -> Result<Value, AppError> {
        let note = util::parse_text(note, "note", 8000, true)?;
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        load_case_tx(&mut tx, case_id).await?;
        let res =
            sqlx::query("INSERT INTO case_notes(case_id,author,note,created_at) VALUES(?,?,?,?)")
                .bind(case_id)
                .bind(actor)
                .bind(&note)
                .bind(self.now())
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
        let note_id = res.last_insert_rowid();
        self.audit(
            &mut tx,
            actor,
            "add_note",
            "case",
            Some(case_id.to_string()),
            json!({"note_id": note_id}),
        )
        .await?;
        let row = sqlx::query("SELECT * FROM case_notes WHERE note_id=?")
            .bind(note_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(row_json(&row))
    }

    pub async fn add_variance_reason(
        &self,
        case_id: i64,
        metric: &Value,
        reason: &Value,
        actor: &str,
    ) -> Result<Value, AppError> {
        let metric = metric.as_str().unwrap_or("");
        if !VARIANCE_METRICS.contains(&metric) {
            return Err(AppError::bad("unsupported variance metric"));
        }
        let reason = util::parse_text(reason, "reason", 2000, true)?;
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        load_case_tx(&mut tx, case_id).await?;
        let res = sqlx::query(
            "INSERT INTO variance_reasons(case_id,metric,reason,author,created_at) VALUES(?,?,?,?,?)",
        )
        .bind(case_id)
        .bind(metric)
        .bind(&reason)
        .bind(actor)
        .bind(self.now())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let reason_id = res.last_insert_rowid();
        self.audit(
            &mut tx,
            actor,
            "add_variance_reason",
            "case",
            Some(case_id.to_string()),
            json!({"reason_id": reason_id, "metric": metric}),
        )
        .await?;
        let row = sqlx::query("SELECT * FROM variance_reasons WHERE reason_id=?")
            .bind(reason_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(row_json(&row))
    }

    pub async fn variance(
        &self,
        case_id: i64,
        actor: &str,
        as_of: Option<&str>,
    ) -> Result<Value, AppError> {
        let as_of_date = match as_of {
            Some(v) if !v.is_empty() => Some(money::require_date(&json!(v), "as_of")?),
            _ => None,
        };
        let today = self.today();
        let mut conn = self.connect(true).await?;
        let case = load_case(&mut conn, case_id).await?;
        let discharge = case.get("discharge_date").and_then(|v| v.as_str());
        let los = money::length_of_stay(
            case["admission_date"].as_str().unwrap_or(""),
            discharge,
            as_of_date.as_deref().or(Some(today.as_str())),
        );
        let mut result = Map::new();
        result.insert(
            "los".into(),
            json!({
                "expected": case["estimated_los"],
                "actual": los,
                "variance": los - case["estimated_los"].as_i64().unwrap_or(0),
                "basis": if discharge.is_some() { "discharge" } else { "as_of" },
            }),
        );
        let pairs = [
            (
                "charges",
                "estimated_charges_cents",
                Some("actual_charges_cents"),
            ),
            (
                "fixed_cost",
                "estimated_fixed_cost_cents",
                Some("actual_fixed_cents"),
            ),
            (
                "variable_cost",
                "estimated_variable_cost_cents",
                Some("actual_variable_cents"),
            ),
            ("reimbursement", "estimated_reimbursement_cents", None),
        ];
        for (name, expected_key, actual_key) in pairs {
            let expected = case[expected_key].as_i64().unwrap_or(0);
            let actual = actual_key.and_then(|k| case[k].as_i64());
            result.insert(
                name.into(),
                json!({
                    "expected": fmt(Some(expected)),
                    "actual": fmt(actual),
                    "variance": actual.map(|a| fmt(Some(a - expected))).unwrap_or(None),
                }),
            );
        }
        let items = sqlx::query("SELECT * FROM actual_items WHERE case_id=? ORDER BY day, item_id")
            .bind(case_id)
            .fetch_all(&mut conn)
            .await
            .map_err(db_err)?;
        let notes = sqlx::query("SELECT * FROM case_notes WHERE case_id=? ORDER BY note_id")
            .bind(case_id)
            .fetch_all(&mut conn)
            .await
            .map_err(db_err)?;
        let reasons =
            sqlx::query("SELECT * FROM variance_reasons WHERE case_id=? ORDER BY reason_id")
                .bind(case_id)
                .fetch_all(&mut conn)
                .await
                .map_err(db_err)?;
        result.insert(
            "actual_items".into(),
            Value::Array(items.iter().map(|r| money_view(&row_json(r))).collect()),
        );
        result.insert(
            "notes".into(),
            Value::Array(notes.iter().map(row_json).collect()),
        );
        result.insert(
            "variance_reasons".into(),
            Value::Array(reasons.iter().map(row_json).collect()),
        );
        let mut tx = conn.begin().await.map_err(db_err)?;
        self.audit(
            &mut tx,
            actor,
            "read_variance",
            "case",
            Some(case_id.to_string()),
            json!({}),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        Ok(json!({"case": money_view(&case), "variance": result}))
    }

    fn today(&self) -> String {
        let now = self.clock.now();
        if now.len() >= 10 {
            now[..10].to_string()
        } else {
            money::today_iso()
        }
    }
}

struct CleanItem {
    day: i64,
    department: String,
    category: String,
    item: String,
    quantity_milli: i64,
    unit_cost_cents: i64,
    cost_type: String,
}

fn clean_item(item: &Value) -> Result<CleanItem, AppError> {
    if !item.is_object() {
        return Err(AppError::bad("resource item must be an object"));
    }
    let cost_type = item
        .get("cost_type")
        .and_then(|v| v.as_str())
        .unwrap_or("variable");
    if !COST_TYPES.iter().any(|(k, _)| *k == cost_type) {
        return Err(AppError::bad(
            "cost_type must be fixed, variable, or charge",
        ));
    }
    Ok(CleanItem {
        day: util::parse_int(&field_or(item, "day", json!(0)), "day", Some(0), Some(3650))?,
        department: util::parse_text(field(item, "department"), "department", 80, false)?,
        category: util::parse_text(field(item, "category"), "category", 80, false)?,
        item: util::parse_text(field(item, "item"), "item", 200, true)?,
        quantity_milli: to_milli(&field_or(item, "quantity", json!(1)), "quantity")?,
        unit_cost_cents: to_cents(&field_or(item, "unit_cost", json!(0)), "unit_cost")?,
        cost_type: cost_type.to_string(),
    })
}

async fn load_case(conn: &mut SqliteConnection, case_id: i64) -> Result<Value, AppError> {
    let row = sqlx::query("SELECT * FROM cases WHERE case_id=?")
        .bind(case_id)
        .fetch_optional(conn)
        .await
        .map_err(db_err)?;
    row.map(|r| row_json(&r))
        .ok_or_else(|| AppError::missing(format!("Unknown case {case_id}")))
}

async fn load_case_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    case_id: i64,
) -> Result<Value, AppError> {
    let row = sqlx::query("SELECT * FROM cases WHERE case_id=?")
        .bind(case_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db_err)?;
    row.map(|r| row_json(&r))
        .ok_or_else(|| AppError::missing(format!("Unknown case {case_id}")))
}

fn money_view(row: &Value) -> Value {
    let Some(map) = row.as_object() else {
        return row.clone();
    };
    let mut out = Map::new();
    for (key, value) in map {
        if let Some(stem) = key.strip_suffix("_cents") {
            out.insert(stem.to_string(), json!(fmt(value.as_i64())));
        } else if key == "quantity_milli" {
            out.insert(
                "quantity".into(),
                json!(fmt_qty(value.as_i64().unwrap_or(0))),
            );
        } else {
            out.insert(key.clone(), value.clone());
        }
    }
    Value::Object(out)
}

fn row_json(row: &SqliteRow) -> Value {
    let mut obj = Map::new();
    for col in row.columns() {
        let name = col.name();
        let value = if let Ok(v) = row.try_get::<Option<i64>, _>(name) {
            match v {
                Some(n) => json!(n),
                None => Value::Null,
            }
        } else if let Ok(v) = row.try_get::<Option<f64>, _>(name) {
            match v {
                Some(n) => json!(n),
                None => Value::Null,
            }
        } else if let Ok(v) = row.try_get::<Option<String>, _>(name) {
            match v {
                Some(s) => Value::String(s),
                None => Value::Null,
            }
        } else {
            Value::Null
        };
        obj.insert(name.to_string(), value);
    }
    Value::Object(obj)
}

fn audit_json(row: &SqliteRow) -> Value {
    let mut value = row_json(row);
    if let Some(text) = value.get("details").and_then(|v| v.as_str()) {
        value["details"] = serde_json::from_str(text).unwrap_or(json!({}));
    }
    value
}

fn field<'a>(data: &'a Value, key: &str) -> &'a Value {
    data.get(key).unwrap_or(&Value::Null)
}

fn field_or(data: &Value, key: &str, default: Value) -> Value {
    data.get(key).cloned().unwrap_or(default)
}

fn is_blank(value: &Value) -> bool {
    value.is_null() || value.as_str() == Some("")
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64() != Some(0) && n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn actor_ok(actor: &str) -> bool {
    let len = actor.chars().count();
    (1..=64).contains(&len)
        && actor
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '@' | '-'))
}

pub fn loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

pub fn bind_allowed(host: &str, tls: bool, behind_proxy: bool) -> Result<(), AppError> {
    if !loopback_host(host) && !tls && !behind_proxy {
        return Err(AppError::bad(
            "binding beyond loopback requires --tls-cert/--tls-key or --behind-tls-proxy",
        ));
    }
    Ok(())
}

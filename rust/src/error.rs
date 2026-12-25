// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use std::fmt;

/// Client and server failures. Internal errors carry no detail so logs and
/// HTTP bodies cannot leak identifiers, tokens, or SQL parameters.
#[derive(Debug)]
pub enum AppError {
    BadRequest(String),
    NotFound(String),
    Forbidden(String),
    Conflict,
    PayloadTooLarge,
    Internal,
    Msg(String),
}

impl AppError {
    pub fn bad(msg: impl Into<String>) -> Self {
        Self::BadRequest(msg.into())
    }

    pub fn missing(msg: impl Into<String>) -> Self {
        Self::NotFound(msg.into())
    }

    pub fn forbid(msg: impl Into<String>) -> Self {
        Self::Forbidden(msg.into())
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadRequest(m) | Self::NotFound(m) | Self::Forbidden(m) | Self::Msg(m) => {
                f.write_str(m)
            }
            Self::Conflict => f.write_str("conflict with existing data"),
            Self::PayloadTooLarge => f.write_str("request body too large"),
            Self::Internal => f.write_str("internal error"),
        }
    }
}

pub fn db_err(err: sqlx::Error) -> AppError {
    if is_conflict(&err) {
        AppError::Conflict
    } else {
        AppError::Internal
    }
}

fn is_conflict(err: &sqlx::Error) -> bool {
    match err {
        sqlx::Error::Database(db) => {
            if db.is_unique_violation() || db.is_foreign_key_violation() || db.is_check_violation()
            {
                return true;
            }
            let code = db.code().unwrap_or_default();
            matches!(code.as_ref(), "19" | "1555" | "2067" | "787" | "275")
        }
        _ => false,
    }
}

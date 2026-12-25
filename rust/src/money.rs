// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.
//! Exact money and quantity handling: integer cents and integer thousandths (no floats).

use rust_decimal::Decimal;
use serde_json::Value;

use crate::error::AppError;

pub const MAX_CENTS: i64 = 10_i64.pow(13);

pub fn to_cents(value: &Value, field: &str) -> Result<i64, AppError> {
    if value.is_boolean() {
        return Err(AppError::bad(format!("{field} must be an amount")));
    }
    let raw = if value.is_null() || value.as_str() == Some("") {
        "0".to_string()
    } else {
        decimal_text(value).ok_or_else(|| AppError::bad(format!("{field} must be an amount")))?
    };
    let amount: Decimal = raw
        .trim()
        .parse()
        .map_err(|_| AppError::bad(format!("{field} must be an amount")))?;
    if !amount.is_sign_positive() && !amount.is_zero() {
        return Err(AppError::bad(format!(
            "{field} must be a finite non-negative amount"
        )));
    }
    if amount.is_sign_negative() {
        return Err(AppError::bad(format!(
            "{field} must be a finite non-negative amount"
        )));
    }
    let quantized = amount.round_dp(2);
    if amount != quantized {
        return Err(AppError::bad(format!(
            "{field} must have at most 2 decimal places"
        )));
    }
    let cents = (amount * Decimal::from(100))
        .trunc()
        .to_string()
        .parse::<i64>()
        .map_err(|_| AppError::bad(format!("{field} is too large")))?;
    if cents > MAX_CENTS {
        return Err(AppError::bad(format!("{field} is too large")));
    }
    Ok(cents)
}

pub fn to_milli(value: &Value, field: &str) -> Result<i64, AppError> {
    if value.is_boolean() {
        return Err(AppError::bad(format!("{field} must be a number")));
    }
    let raw = if value.is_null() || value.as_str() == Some("") {
        "1".to_string()
    } else {
        decimal_text(value).ok_or_else(|| AppError::bad(format!("{field} must be a number")))?
    };
    let qty: Decimal = raw
        .trim()
        .parse()
        .map_err(|_| AppError::bad(format!("{field} must be a number")))?;
    if qty.is_sign_negative() {
        return Err(AppError::bad(format!(
            "{field} must be a finite non-negative number"
        )));
    }
    let quantized = qty.round_dp(3);
    if qty != quantized {
        return Err(AppError::bad(format!(
            "{field} must have at most 3 decimal places"
        )));
    }
    if qty > Decimal::from(1_000_000_000i64) {
        return Err(AppError::bad(format!("{field} is too large")));
    }
    let milli = (qty * Decimal::from(1000))
        .trunc()
        .to_string()
        .parse::<i64>()
        .map_err(|_| AppError::bad(format!("{field} is too large")))?;
    Ok(milli)
}

/// quantity x unit cost, rounded half-up to the cent.
pub fn line_cents(quantity_milli: i64, unit_cents: i64) -> i64 {
    let exact = Decimal::from(quantity_milli) * Decimal::from(unit_cents) / Decimal::from(1000);
    exact
        .round_dp_with_strategy(0, rust_decimal::RoundingStrategy::MidpointAwayFromZero)
        .to_string()
        .parse()
        .unwrap_or(0)
}

pub fn fmt(cents: Option<i64>) -> Option<String> {
    let cents = cents?;
    let sign = if cents < 0 { "-" } else { "" };
    let cents = cents.unsigned_abs();
    Some(format!("{sign}{}.{:02}", cents / 100, cents % 100))
}

pub fn fmt_qty(milli: i64) -> String {
    let text = format!("{}", Decimal::from(milli) / Decimal::from(1000));
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        text
    }
}

fn decimal_text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

pub fn length_of_stay(admission: &str, discharge: Option<&str>, as_of: Option<&str>) -> i64 {
    let end = discharge
        .filter(|s| !s.is_empty())
        .or(as_of.filter(|s| !s.is_empty()))
        .map(str::to_string)
        .unwrap_or_else(today_iso);
    let start = parse_date(admission).unwrap_or(0);
    let finish = parse_date(&end).unwrap_or(start);
    (finish - start).max(0)
}

pub fn today_iso() -> String {
    let now = time::OffsetDateTime::now_utc();
    format!(
        "{:04}-{:02}-{:02}",
        now.year(),
        now.month() as u8,
        now.day()
    )
}

pub fn parse_date(value: &str) -> Option<i64> {
    let parts: Vec<&str> = value.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let y: i32 = parts[0].parse().ok()?;
    let m: u8 = parts[1].parse().ok()?;
    let d: u8 = parts[2].parse().ok()?;
    let month = time::Month::try_from(m).ok()?;
    let date = time::Date::from_calendar_date(y, month, d).ok()?;
    Some(date.to_julian_day() as i64)
}

pub fn require_date(value: &Value, field: &str) -> Result<String, AppError> {
    let text = match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => value.to_string().trim_matches('"').to_string(),
    };
    if parse_date(&text).is_none() || text.len() != 10 {
        return Err(AppError::bad(format!(
            "{field} must be an ISO date (YYYY-MM-DD)"
        )));
    }
    Ok(text)
}

// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use base64::Engine;
use serde_json::{Map, Number, Value};
use subtle::ConstantTimeEq;
use unicode_normalization::UnicodeNormalization;

use crate::error::AppError;

pub const SENSITIVE_KEYS: &[&str] = &[
    "ssn",
    "password",
    "password_hash",
    "token",
    "secret",
    "api_key",
];

#[derive(Clone)]
pub struct Clock {
    fixed: Option<Arc<Mutex<String>>>,
}

impl Clock {
    pub fn system() -> Self {
        Self { fixed: None }
    }

    pub fn fixed(iso: impl Into<String>) -> Self {
        Self {
            fixed: Some(Arc::new(Mutex::new(iso.into()))),
        }
    }

    pub fn now(&self) -> String {
        if let Some(slot) = &self.fixed {
            return slot.lock().expect("clock").clone();
        }
        let now = time::OffsetDateTime::now_utc();
        let us = now.microsecond();
        let base = format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            now.year(),
            now.month() as u8,
            now.day(),
            now.hour(),
            now.minute(),
            now.second()
        );
        if us == 0 {
            format!("{base}+00:00")
        } else {
            format!("{base}.{us:06}+00:00")
        }
    }
}

pub fn token_urlsafe(nbytes: usize) -> String {
    let mut buf = vec![0u8; nbytes];
    getrandom::getrandom(&mut buf).expect("getrandom");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf)
}

pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(data))
}

pub fn ct_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

pub fn norm(value: &str) -> String {
    let nfkd: String = value.nfkd().collect();
    let ascii: String = nfkd.chars().filter(|c| c.is_ascii()).collect();
    ascii
        .to_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

pub fn parse_bool(value: &Value, field: &str) -> Result<bool, AppError> {
    match value {
        Value::Bool(b) => Ok(*b),
        Value::Number(n) => {
            if n.as_i64() == Some(0) {
                Ok(false)
            } else if n.as_i64() == Some(1) {
                Ok(true)
            } else {
                Err(AppError::bad(format!("{field} must be a boolean")))
            }
        }
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Ok(true),
            "false" | "0" | "no" | "off" => Ok(false),
            _ => Err(AppError::bad(format!("{field} must be a boolean"))),
        },
        _ => Err(AppError::bad(format!("{field} must be a boolean"))),
    }
}

pub fn parse_int(
    value: &Value,
    field: &str,
    minimum: Option<i64>,
    maximum: Option<i64>,
) -> Result<i64, AppError> {
    if matches!(value, Value::Bool(_) | Value::Null) {
        return Err(AppError::bad(format!("{field} must be an integer")));
    }
    let number = match value {
        Value::String(s) => s
            .trim()
            .parse::<i64>()
            .map_err(|_| AppError::bad(format!("{field} must be an integer")))?,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if n.is_f64() {
                    let f = n.as_f64().unwrap_or(0.0);
                    if f != i as f64 {
                        return Err(AppError::bad(format!("{field} must be an integer")));
                    }
                }
                i
            } else if let Some(f) = n.as_f64() {
                let i = f as i64;
                if f != i as f64 {
                    return Err(AppError::bad(format!("{field} must be an integer")));
                }
                i
            } else {
                return Err(AppError::bad(format!("{field} must be an integer")));
            }
        }
        _ => return Err(AppError::bad(format!("{field} must be an integer"))),
    };
    if let Some(min) = minimum {
        if number < min {
            return Err(AppError::bad(format!("{field} must be >= {min}")));
        }
    }
    if let Some(max) = maximum {
        if number > max {
            return Err(AppError::bad(format!("{field} must be <= {max}")));
        }
    }
    Ok(number)
}

pub fn parse_text(
    value: &Value,
    field: &str,
    max_length: usize,
    required: bool,
) -> Result<String, AppError> {
    let text = match value {
        Value::Null => String::new(),
        Value::Bool(_) | Value::Array(_) | Value::Object(_) => {
            return Err(AppError::bad(format!("{field} must be text")));
        }
        Value::String(s) => s.clone(),
        Value::Number(n) => number_to_plain(n),
    };
    let text = text.trim().to_string();
    if required && text.is_empty() {
        return Err(AppError::bad(format!("{field} is required")));
    }
    if text.chars().count() > max_length {
        return Err(AppError::bad(format!(
            "{field} exceeds {max_length} characters"
        )));
    }
    if text
        .chars()
        .any(|ch| (ch as u32) < 32 && ch != '\t' && ch != '\n' && ch != '\r')
    {
        return Err(AppError::bad(format!(
            "{field} contains control characters"
        )));
    }
    Ok(text)
}

fn number_to_plain(n: &Number) -> String {
    if n.is_f64() {
        let f = n.as_f64().unwrap_or(0.0);
        if f.fract() == 0.0 && f.is_finite() {
            format!("{}", f as i64)
        } else {
            py_float(f)
        }
    } else if let Some(i) = n.as_i64() {
        i.to_string()
    } else if let Some(u) = n.as_u64() {
        u.to_string()
    } else {
        String::new()
    }
}

pub fn value_str(v: Option<&Value>) -> Value {
    v.cloned().unwrap_or(Value::Null)
}

pub fn scrub(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut clean = Map::new();
            for (key, item) in map {
                if SENSITIVE_KEYS.iter().any(|s| key.eq_ignore_ascii_case(s)) {
                    continue;
                }
                let next = if item.is_object() {
                    scrub(item)
                } else {
                    item.clone()
                };
                clean.insert(key.clone(), next);
            }
            Value::Object(clean)
        }
        other => other.clone(),
    }
}

pub fn sort_keys(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<_> = map.keys().cloned().collect();
            keys.sort();
            let mut out = Map::new();
            for key in keys {
                if let Some(item) = map.get(&key) {
                    out.insert(key, sort_keys(item));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(sort_keys).collect()),
        other => other.clone(),
    }
}

pub fn py_dumps(value: &Value) -> String {
    let mut out = String::new();
    dump_py(value, &mut out);
    out
}

fn dump_py(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => {
            if n.is_f64() {
                out.push_str(&py_float(n.as_f64().unwrap_or(0.0)));
            } else if let Some(i) = n.as_i64() {
                out.push_str(&i.to_string());
            } else if let Some(u) = n.as_u64() {
                out.push_str(&u.to_string());
            }
        }
        Value::String(s) => push_py_string(out, s),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                dump_py(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (k, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                push_py_string(out, k);
                out.push_str(": ");
                dump_py(v, out);
            }
            out.push('}');
        }
    }
}

pub fn py_float(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n.is_infinite() {
        return if n.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        };
    }
    let s = format!("{n}");
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{s}.0")
    }
}

fn push_py_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if (c as u32) > 0x7f => {
                let u = c as u32;
                if u > 0xFFFF {
                    let v = u - 0x10000;
                    let hi = 0xD800 + (v >> 10);
                    let lo = 0xDC00 + (v & 0x3FF);
                    out.push_str(&format!("\\u{hi:04x}\\u{lo:04x}"));
                } else {
                    out.push_str(&format!("\\u{u:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub fn python_round(x: f64, ndigits: i32) -> f64 {
    let p = 10f64.powi(ndigits);
    let y = x * p;
    let down = y.floor();
    let diff = y - down;
    let rounded = if (diff - 0.5).abs() <= 1e-10 {
        if (down as i64).rem_euclid(2) == 0 {
            down
        } else {
            down + 1.0
        }
    } else if diff > 0.5 {
        down + 1.0
    } else {
        down
    };
    rounded / p
}

pub fn obj() -> Map<String, Value> {
    Map::new()
}

pub fn object(map: Map<String, Value>) -> Value {
    Value::Object(map)
}

/// Ratcliff/Obershelp ratio matching `difflib.SequenceMatcher(None, a, b).ratio()`.
pub fn sequence_ratio(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let len = a.len() + b.len();
    if len == 0 {
        return 1.0;
    }
    let matches = matching_blocks(&a, &b)
        .into_iter()
        .map(|(_, _, k)| k)
        .sum::<usize>();
    2.0 * matches as f64 / len as f64
}

fn matching_blocks(a: &[char], b: &[char]) -> Vec<(usize, usize, usize)> {
    let mut b2j: HashMap<char, Vec<usize>> = HashMap::new();
    for (i, ch) in b.iter().enumerate() {
        b2j.entry(*ch).or_default().push(i);
    }
    let n = b.len();
    if n >= 200 {
        let ntest = n / 100 + 1;
        let popular: HashSet<char> = b2j
            .iter()
            .filter(|(_, idxs)| idxs.len() > ntest)
            .map(|(ch, _)| *ch)
            .collect();
        for ch in popular {
            b2j.remove(&ch);
        }
    }
    let la = a.len();
    let lb = b.len();
    let mut queue = vec![(0usize, la, 0usize, lb)];
    let mut blocks = Vec::new();
    while let Some((alo, ahi, blo, bhi)) = queue.pop() {
        let (i, j, k) = find_longest(a, b, &b2j, alo, ahi, blo, bhi);
        if k > 0 {
            blocks.push((i, j, k));
            if alo < i && blo < j {
                queue.push((alo, i, blo, j));
            }
            if i + k < ahi && j + k < bhi {
                queue.push((i + k, ahi, j + k, bhi));
            }
        }
    }
    blocks.sort();
    let mut collapsed = Vec::new();
    let mut i1 = 0usize;
    let mut j1 = 0usize;
    let mut k1 = 0usize;
    let mut have = false;
    for (i2, j2, k2) in blocks {
        if have && i1 + k1 == i2 && j1 + k1 == j2 {
            k1 += k2;
        } else {
            if have && k1 > 0 {
                collapsed.push((i1, j1, k1));
            }
            i1 = i2;
            j1 = j2;
            k1 = k2;
            have = true;
        }
    }
    if have && k1 > 0 {
        collapsed.push((i1, j1, k1));
    }
    collapsed.push((la, lb, 0));
    collapsed
}

#[allow(clippy::needless_range_loop)]
fn find_longest(
    a: &[char],
    b: &[char],
    b2j: &HashMap<char, Vec<usize>>,
    alo: usize,
    ahi: usize,
    blo: usize,
    bhi: usize,
) -> (usize, usize, usize) {
    let mut besti = alo;
    let mut bestj = blo;
    let mut bestsize = 0usize;
    let mut j2len: HashMap<usize, usize> = HashMap::new();
    for i in alo..ahi {
        let mut newj2len = HashMap::new();
        if let Some(indices) = b2j.get(&a[i]) {
            for &j in indices {
                if j < blo {
                    continue;
                }
                if j >= bhi {
                    break;
                }
                let prev = if j == 0 {
                    0
                } else {
                    j2len.get(&(j - 1)).copied().unwrap_or(0)
                };
                let k = prev + 1;
                newj2len.insert(j, k);
                if k > bestsize {
                    besti = i + 1 - k;
                    bestj = j + 1 - k;
                    bestsize = k;
                }
            }
        }
        j2len = newj2len;
    }
    while besti > alo && bestj > blo && a[besti - 1] == b[bestj - 1] {
        besti -= 1;
        bestj -= 1;
        bestsize += 1;
    }
    while besti + bestsize < ahi
        && bestj + bestsize < bhi
        && a[besti + bestsize] == b[bestj + bestsize]
    {
        bestsize += 1;
    }
    (besti, bestj, bestsize)
}

pub fn py_percent(ratio: f64, decimals: usize) -> String {
    let scale = 10f64.powi(decimals as i32);
    let scaled = python_round(ratio * 100.0 * scale, 0);
    let value = scaled / scale;
    if decimals == 0 {
        format!("{}%", value as i64)
    } else {
        format!("{:.*}%", decimals, value)
    }
}

pub fn fmt_weight(weight: f64) -> String {
    format!("{weight:.3}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sequence_matches_difflib_samples() {
        let cases = [
            ("QUINTERO", "QUINTEROS", 0.9411764705882353),
            ("ALDA", "ALDA", 1.0),
            ("EXAMPLE", "EXAMPEL", 0.8571428571428571),
            ("MARTEN", "MARTIN", 0.8333333333333334),
            ("", "X", 0.0),
            ("ABC", "XYZ", 0.0),
            ("QUILL", "QUINTERO", 0.46153846153846156),
        ];
        for (a, b, expect) in cases {
            let got = sequence_ratio(a, b);
            assert!((got - expect).abs() < 1e-12, "{a} {b} {got} != {expect}");
        }
    }

    #[test]
    fn parse_bool_and_int() {
        assert!(parse_bool(&json!(true), "v").unwrap());
        assert!(!parse_bool(&json!("No"), "v").unwrap());
        assert!(!parse_bool(&json!(0), "v").unwrap());
        assert!(parse_bool(&json!("1"), "v").unwrap());
        assert!(parse_bool(&json!("maybe"), "v").is_err());
        assert_eq!(parse_int(&json!("5"), "x", Some(1), Some(10)).unwrap(), 5);
        assert!(parse_int(&json!(1.5), "x", Some(1), Some(10)).is_err());
        assert!(parse_int(&json!(true), "x", None, None).is_err());
    }

    #[test]
    fn scrub_drops_ssn_key() {
        let v = json!({"ssn": "x", "a": 1, "nested": {"password": "p", "b": 2}});
        assert_eq!(scrub(&v), json!({"a": 1, "nested": {"b": 2}}));
    }

    #[test]
    fn dumps_spaces_and_float() {
        assert_eq!(py_dumps(&json!({"status": "ok"})), r#"{"status": "ok"}"#);
        let n = Value::Number(Number::from_f64(1.0).unwrap());
        assert_eq!(py_dumps(&n), "1.0");
    }
}

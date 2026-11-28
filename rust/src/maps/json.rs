//! Lenient JSON access. Community maps come from many editors: numbers are sometimes written as
//! floats (`1.0`) where ints are expected, as strings, or as `null`; v4 files omit default values.
//! So we read a `serde_json::Value` tree and pull fields out with forgiving accessors.

use serde_json::{Map, Value};

use super::MapError;

pub type Obj = Map<String, Value>;

/// Parse a `.dat` file, tolerating a UTF-8 byte-order mark.
pub fn parse(bytes: &[u8], file: &str) -> Result<Value, MapError> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    serde_json::from_slice(bytes).map_err(|e| MapError::Json { file: file.to_string(), message: e.to_string() })
}

/// Number from a number, numeric string or bool; non-finite values count as missing.
fn as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(*b as i32 as f64),
        _ => None,
    }
    .filter(|f| f.is_finite())
}

/// Numeric field, else 0.
pub fn num(o: &Obj, key: &str) -> f64 {
    num_opt(o, key).unwrap_or(0.0)
}

/// Numeric field, if present and numeric.
pub fn num_opt(o: &Obj, key: &str) -> Option<f64> {
    o.get(key).and_then(as_f64)
}

/// Integer field, rounding floats (`1.0` → 1). Defaults to 0.
pub fn int(o: &Obj, key: &str) -> i64 {
    int_opt(o, key).unwrap_or(0)
}

/// Integer field (floats rounded), if present.
pub fn int_opt(o: &Obj, key: &str) -> Option<i64> {
    num_opt(o, key).map(|f| f.round() as i64)
}

/// Boolean field (also `0`/`1` and numeric strings), if present.
pub fn bool_opt(o: &Obj, key: &str) -> Option<bool> {
    num_opt(o, key).map(|v| v != 0.0)
}

/// String field, else empty.
pub fn string(o: &Obj, key: &str) -> String {
    string_opt(o, key).unwrap_or_default()
}

/// String field; numbers are accepted and stringified.
pub fn string_opt(o: &Obj, key: &str) -> Option<String> {
    match o.get(key)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Objects in an array field; non-object entries are skipped. Missing → empty.
pub fn objects<'a>(o: &'a Obj, key: &str) -> impl Iterator<Item = &'a Obj> {
    o.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object)
}

/// Object field, if it is one.
pub fn object<'a>(o: &'a Obj, key: &str) -> Option<&'a Obj> {
    o.get(key).and_then(Value::as_object)
}

/// Strings in an array field.
pub fn strings(o: &Obj, key: &str) -> Vec<String> {
    o.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

/// The top-level object, or a format error.
pub fn root<'a>(v: &'a Value, file: &str) -> Result<&'a Obj, MapError> {
    v.as_object().ok_or_else(|| MapError::Format { file: file.to_string(), message: "top level is not an object".into() })
}

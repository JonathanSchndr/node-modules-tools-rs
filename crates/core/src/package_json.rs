use crate::error::Result;
use serde_json::Value;
use std::fs;
use std::path::Path;

pub fn read_package_json(path: &Path) -> Result<Value> {
    let raw = fs::read_to_string(path)?;
    let stripped = strip_bom(&raw);
    Ok(serde_json::from_str(stripped)?)
}

pub fn strip_bom(content: &str) -> &str {
    content.strip_prefix('\u{feff}').unwrap_or(content)
}

pub fn string_field<'a>(json: &'a Value, key: &str) -> Option<&'a str> {
    json.get(key).and_then(Value::as_str)
}

pub fn object_keys(json: &Value, key: &str) -> Vec<String> {
    json.get(key)
        .and_then(Value::as_object)
        .map(|obj| obj.keys().cloned().collect())
        .unwrap_or_default()
}

pub fn bool_field(json: &Value, key: &str) -> Option<bool> {
    json.get(key).and_then(Value::as_bool)
}

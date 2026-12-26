//! The part of JSON Schema that commands and settings use, so that others can read it too.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Type {
    Object,
    Array,
    String,
    Integer,
    Number,
    Boolean,
}

/// Everything is optional; an empty schema takes any value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Schema {
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<Type>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, Schema>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub required: Vec<String>,
    /// False refuses properties that are not listed. Worth it for destructive commands, where a misspelt one should not be passed over.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additional_properties: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Box<Schema>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_items: Option<usize>,
    #[serde(rename = "enum", skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    /// Words that are not checked here. The manifest check warns about them.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Schema {
    pub fn of(kind: Type) -> Self {
        Self { kind: Some(kind), ..Self::default() }
    }

    /// What is wrong with a value. Names the place and the rule, never the value: it may be private.
    pub fn check(&self, value: &Value) -> Result<(), String> {
        self.check_at("", value)
    }

    fn check_at(&self, at: &str, value: &Value) -> Result<(), String> {
        let wrong = |rule: String| Err(format!("{} {rule}", if at.is_empty() { "the value" } else { at }));
        let fits = match self.kind {
            None => true,
            Some(Type::Object) => value.is_object(),
            Some(Type::Array) => value.is_array(),
            Some(Type::String) => value.is_string(),
            Some(Type::Integer) => value.is_i64() || value.is_u64() || value.as_f64().is_some_and(|n| n.fract() == 0.0),
            Some(Type::Number) => value.is_number(),
            Some(Type::Boolean) => value.is_boolean(),
        };
        if let (false, Some(kind)) = (fits, self.kind) {
            return wrong(format!("has to be of type {}", format!("{kind:?}").to_lowercase()));
        }
        if self.options.as_ref().is_some_and(|o| !o.contains(value)) {
            return wrong("is none of the choices".into());
        }
        if let Some(n) = value.as_f64() {
            if let Some(min) = self.minimum.filter(|&m| n < m) {
                return wrong(format!("has to be at least {min}"));
            }
            if let Some(max) = self.maximum.filter(|&m| n > m) {
                return wrong(format!("has to be at most {max}"));
            }
        }
        if let Some(s) = value.as_str() {
            let n = s.chars().count();
            if let Some(min) = self.min_length.filter(|&m| n < m) {
                return wrong(format!("has to have at least {min} characters"));
            }
            if let Some(max) = self.max_length.filter(|&m| n > m) {
                return wrong(format!("has to have at most {max} characters"));
            }
        }
        if let Some(list) = value.as_array() {
            if let Some(max) = self.max_items.filter(|&m| list.len() > m) {
                return wrong(format!("has to have at most {max} entries"));
            }
            if let Some(items) = &self.items {
                for (i, v) in list.iter().enumerate() {
                    items.check_at(&format!("{at}[{i}]"), v)?;
                }
            }
        }
        if let Some(map) = value.as_object() {
            let below = |key: &str| if at.is_empty() { key.to_owned() } else { format!("{at}.{key}") };
            if let Some(key) = self.required.iter().find(|k| !map.contains_key(*k)) {
                return Err(format!("{} is missing", below(key)));
            }
            for (key, v) in map {
                match self.properties.get(key) {
                    Some(s) => s.check_at(&below(key), v)?,
                    None if self.additional_properties == Some(false) => return wrong("has a property that is not listed".into()),
                    None => {}
                }
            }
        }
        Ok(())
    }

    /// Every schema in this one, with where it is.
    pub(crate) fn each(&self, at: &str, f: &mut dyn FnMut(&str, &Schema)) {
        f(at, self);
        for (key, s) in &self.properties {
            s.each(&format!("{at}.properties.{key}"), f);
        }
        if let Some(s) = &self.items {
            s.each(&format!("{at}.items"), f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn schema_checks_values_and_names_the_place() {
        let s: Schema = serde_json::from_value(json!({
            "type": "object", "required": ["path"], "additionalProperties": false,
            "properties": {
                "path": { "type": "string", "minLength": 1 },
                "delay": { "type": "integer", "minimum": 0, "maximum": 10 },
                "tags": { "type": "array", "maxItems": 2, "items": { "enum": ["a", "b"] } }
            }
        }))
        .unwrap();
        assert_eq!(s.check(&json!({ "path": "x", "delay": 3, "tags": ["a"] })), Ok(()));
        for (value, says) in [
            (json!([]), "the value has to be of type object"),
            (json!({}), "path is missing"),
            (json!({ "path": "" }), "path has to have at least 1 characters"),
            (json!({ "path": "x", "delay": 1.5 }), "delay has to be of type integer"),
            (json!({ "path": "x", "delay": 11 }), "delay has to be at most 10"),
            (json!({ "path": "x", "tags": ["a", "secret"] }), "tags[1] is none of the choices"),
            (json!({ "path": "x", "pth": 1 }), "the value has a property that is not listed"),
        ] {
            assert_eq!(s.check(&value).unwrap_err(), says);
        }
    }
}

//! Tool argument schemas: a strict subset of JSON Schema, validated in-house.
//!
//! A schema is checked once, when its tool is registered. Anything outside the subset is refused
//! there, so a keyword Delego does not enforce can never look enforced. Every object must say
//! `"additionalProperties": false`: arguments the schema does not name could carry data that no
//! grant, approval screen or digest reader looks at.
//!
//! | Keyword | Allowed on | Meaning |
//! | --- | --- | --- |
//! | `type` | every schema (required) | one of `object`, `array`, `string`, `integer`, `number`, `boolean`, `null` |
//! | `title`, `description` | every schema | text; not enforced |
//! | `properties`, `required`, `additionalProperties` (must be `false`) | `object` | members |
//! | `items` (required), `minItems`, `maxItems` | `array` | elements |
//! | `minLength`, `maxLength` (Unicode scalar values), `enum` (strings) | `string` | text |
//! | `minimum`, `maximum` | `integer`, `number` | inclusive bounds |
//!
//! MCP tool schemas (M5 T5.11, Silviu, 17 Nov 2026) do not widen this subset: a server's schema
//! is closed at review ([`close_for_review`]) and must then pass the same check.

use serde_json::{Map, Value};

/// A schema that passed the subset check.
#[derive(Clone, Debug, PartialEq)]
pub struct ArgumentSchema(Value);

const COMMON: &[&str] = &["type", "title", "description"];

fn keywords(kind: &str) -> &'static [&'static str] {
    match kind {
        "object" => &["properties", "required", "additionalProperties"],
        "array" => &["items", "minItems", "maxItems"],
        "string" => &["minLength", "maxLength", "enum"],
        "integer" | "number" => &["minimum", "maximum"],
        _ => &[],
    }
}

fn count(value: Option<&Value>, path: &str, name: &str) -> Result<Option<u64>, String> {
    match value {
        None => Ok(None),
        Some(v) => v
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("{path}: `{name}` must be a non-negative integer")),
    }
}

fn check(schema: &Value, path: &str) -> Result<(), String> {
    let object = schema
        .as_object()
        .ok_or_else(|| format!("{path}: a schema must be an object"))?;
    let kind = object
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{path}: `type` must be one type name"))?;
    if ![
        "object", "array", "string", "integer", "number", "boolean", "null",
    ]
    .contains(&kind)
    {
        return Err(format!("{path}: unsupported type `{kind}`"));
    }
    for name in object.keys() {
        if !COMMON.contains(&name.as_str()) && !keywords(kind).contains(&name.as_str()) {
            return Err(format!(
                "{path}: keyword `{name}` is not supported for `{kind}`"
            ));
        }
    }
    for annotation in ["title", "description"] {
        if object.get(annotation).is_some_and(|v| !v.is_string()) {
            return Err(format!("{path}: `{annotation}` must be text"));
        }
    }
    match kind {
        "object" => {
            if object.get("additionalProperties") != Some(&Value::Bool(false)) {
                return Err(format!(
                    "{path}: objects must set \"additionalProperties\": false"
                ));
            }
            let empty = Map::new();
            let properties = match object.get("properties") {
                None => &empty,
                Some(Value::Object(properties)) => properties,
                Some(_) => return Err(format!("{path}: `properties` must be an object")),
            };
            for (name, property) in properties {
                check(property, &format!("{path}/properties/{name}"))?;
            }
            if let Some(required) = object.get("required") {
                let names = required
                    .as_array()
                    .ok_or_else(|| format!("{path}: `required` must be a list"))?;
                for name in names {
                    let name = name
                        .as_str()
                        .ok_or_else(|| format!("{path}: `required` must list names"))?;
                    if !properties.contains_key(name) {
                        return Err(format!("{path}: required `{name}` is not a property"));
                    }
                }
            }
        }
        "array" => {
            let items = object
                .get("items")
                .ok_or_else(|| format!("{path}: arrays need `items`"))?;
            check(items, &format!("{path}/items"))?;
            count(object.get("minItems"), path, "minItems")?;
            count(object.get("maxItems"), path, "maxItems")?;
        }
        "string" => {
            count(object.get("minLength"), path, "minLength")?;
            count(object.get("maxLength"), path, "maxLength")?;
            if let Some(values) = object.get("enum") {
                let all_text = values
                    .as_array()
                    .is_some_and(|list| !list.is_empty() && list.iter().all(Value::is_string));
                if !all_text {
                    return Err(format!("{path}: `enum` must be a non-empty list of text"));
                }
            }
        }
        "integer" | "number" => {
            for bound in ["minimum", "maximum"] {
                if object.get(bound).is_some_and(|v| !v.is_number()) {
                    return Err(format!("{path}: `{bound}` must be a number"));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn is_integer(value: &Value) -> bool {
    match value {
        Value::Number(n) => {
            n.is_i64() || n.is_u64() || n.as_f64().is_some_and(|f| f.fract() == 0.0)
        }
        _ => false,
    }
}

fn validate(schema: &Value, value: &Value, path: &str, errors: &mut Vec<String>) {
    let kind = schema["type"].as_str().unwrap_or_default();
    let matches = match kind {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "integer" => is_integer(value),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        _ => false,
    };
    let at = if path.is_empty() { "/" } else { path };
    if !matches {
        errors.push(format!("{at}: expected {kind}"));
        return;
    }
    match value {
        Value::Object(members) => {
            let empty = Map::new();
            let properties = schema["properties"].as_object().unwrap_or(&empty);
            for name in schema["required"].as_array().into_iter().flatten() {
                if let Some(name) = name.as_str()
                    && !members.contains_key(name)
                {
                    errors.push(format!("{at}: missing `{name}`"));
                }
            }
            for (name, member) in members {
                match properties.get(name) {
                    Some(property) => validate(property, member, &format!("{path}/{name}"), errors),
                    None => errors.push(format!("{at}: unexpected `{name}`")),
                }
            }
        }
        Value::Array(items) => {
            let length = items.len() as u64;
            if schema["minItems"].as_u64().is_some_and(|min| length < min) {
                errors.push(format!("{at}: too few items"));
            }
            if schema["maxItems"].as_u64().is_some_and(|max| length > max) {
                errors.push(format!("{at}: too many items"));
            }
            for (index, item) in items.iter().enumerate() {
                validate(&schema["items"], item, &format!("{path}/{index}"), errors);
            }
        }
        Value::String(text) => {
            let length = text.chars().count() as u64;
            if schema["minLength"].as_u64().is_some_and(|min| length < min) {
                errors.push(format!("{at}: too short"));
            }
            if schema["maxLength"].as_u64().is_some_and(|max| length > max) {
                errors.push(format!("{at}: too long"));
            }
            if let Some(allowed) = schema["enum"].as_array()
                && !allowed.iter().any(|v| v.as_str() == Some(text))
            {
                errors.push(format!("{at}: not one of the allowed values"));
            }
        }
        Value::Number(number) => {
            let x = number.as_f64().unwrap_or(f64::NAN);
            if schema["minimum"].as_f64().is_some_and(|min| x < min) {
                errors.push(format!("{at}: below the minimum"));
            }
            if schema["maximum"].as_f64().is_some_and(|max| x > max) {
                errors.push(format!("{at}: above the maximum"));
            }
        }
        _ => {}
    }
}

impl ArgumentSchema {
    /// Accepts `schema` if it stays inside the subset and its root is an object.
    pub fn new(schema: Value) -> Result<Self, String> {
        check(&schema, "")?;
        if schema["type"] != "object" {
            return Err("the arguments must be an object".to_string());
        }
        Ok(ArgumentSchema(schema))
    }

    pub fn value(&self) -> &Value {
        &self.0
    }

    /// Every violation, each with the JSON pointer where it is.
    pub fn validate(&self, arguments: &Value) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        validate(&self.0, arguments, "", &mut errors);
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// Keywords that only describe a schema and constrain nothing: dropped when an MCP tool's
/// schema is closed for review.
const DESCRIPTIVE_ONLY: &[&str] = &["$schema", "$comment", "default", "examples"];

/// An MCP tool's input schema closed for review (M5 T5.11; Silviu, 17 Nov 2026): every object
/// accepts only the members it declares (`additionalProperties: false`, whatever the server
/// said), descriptive-only keywords are dropped, and the result must be inside the subset. A
/// constraint the subset does not check is never dropped: the schema is refused, naming it, so
/// nothing looks checked that is not.
pub fn close_for_review(schema: &Value) -> Result<Value, String> {
    if schema.get("type").and_then(Value::as_str) != Some("object") {
        return Err("an MCP tool's input schema must be of type `object`".to_string());
    }
    let closed = close(schema);
    ArgumentSchema::new(closed.clone())?;
    Ok(closed)
}

fn close(schema: &Value) -> Value {
    let Value::Object(map) = schema else {
        return schema.clone();
    };
    let mut out = Map::new();
    for (key, value) in map {
        if DESCRIPTIVE_ONLY.contains(&key.as_str()) {
            continue;
        }
        let value = match (key.as_str(), value) {
            ("properties", Value::Object(members)) => Value::Object(
                members
                    .iter()
                    .map(|(name, member)| (name.clone(), close(member)))
                    .collect(),
            ),
            ("items", items) => close(items),
            _ => value.clone(),
        };
        out.insert(key.clone(), value);
    }
    if out.get("type").and_then(Value::as_str) == Some("object") {
        out.insert("additionalProperties".to_string(), Value::Bool(false));
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn send_schema() -> ArgumentSchema {
        ArgumentSchema::new(json!({
            "type": "object",
            "description": "Send a message",
            "properties": {
                "to": {"type": "string", "minLength": 3, "maxLength": 50},
                "priority": {"type": "string", "enum": ["low", "high"]},
                "copies": {"type": "integer", "minimum": 1, "maximum": 3},
                "tags": {"type": "array", "items": {"type": "string"}, "maxItems": 2},
                "meta": {"type": "object", "properties": {}, "additionalProperties": false}
            },
            "required": ["to"],
            "additionalProperties": false
        }))
        .expect("inside the subset")
    }

    #[test]
    fn valid_arguments_pass() {
        let schema = send_schema();
        assert_eq!(schema.validate(&json!({"to": "ops@example.test"})), Ok(()));
        assert_eq!(
            schema.validate(
                &json!({"to": "abc", "priority": "high", "copies": 3.0, "tags": ["a"], "meta": {}})
            ),
            Ok(()),
            "3.0 is an integer in JSON Schema"
        );
    }

    #[test]
    fn violations_are_all_reported_with_their_place() {
        let errors = send_schema()
            .validate(&json!({
                "priority": "urgent",
                "copies": 4,
                "tags": ["a", "b", 3],
                "meta": {"x": 1},
                "bcc": "everyone@example.test"
            }))
            .expect_err("invalid");
        for expected in [
            "/: missing `to`",
            "/: unexpected `bcc`",
            "/priority: not one of the allowed values",
            "/copies: above the maximum",
            "/tags: too many items",
            "/tags/2: expected string",
            "/meta: unexpected `x`",
        ] {
            assert!(
                errors.iter().any(|e| e == expected),
                "{expected} in {errors:?}"
            );
        }
        assert_eq!(
            send_schema().validate(&json!({"to": "ab"})),
            Err(vec!["/to: too short".to_string()])
        );
        assert_eq!(
            send_schema().validate(&json!({"to": "abc", "copies": 1.5})),
            Err(vec!["/copies: expected integer".to_string()])
        );
        assert_eq!(
            send_schema().validate(&json!(["to"])),
            Err(vec!["/: expected object".to_string()])
        );
    }

    #[test]
    fn length_counts_characters_not_bytes() {
        let schema = ArgumentSchema::new(json!({
            "type": "object",
            "properties": {"name": {"type": "string", "maxLength": 3}},
            "additionalProperties": false
        }))
        .expect("schema");
        assert_eq!(schema.validate(&json!({"name": "țăî"})), Ok(()));
        assert!(schema.validate(&json!({"name": "țăîș"})).is_err());
    }

    #[test]
    fn schemas_outside_the_subset_are_refused() {
        let object = |extra: Value| {
            let mut schema =
                json!({"type": "object", "properties": {}, "additionalProperties": false});
            for (k, v) in extra.as_object().expect("object") {
                schema[k] = v.clone();
            }
            schema
        };
        for (schema, why) in [
            (
                json!({"type": "object", "properties": {}}),
                "additionalProperties missing",
            ),
            (
                object(json!({"additionalProperties": true})),
                "additionalProperties true",
            ),
            (
                object(json!({"patternProperties": {}})),
                "unsupported keyword",
            ),
            (object(json!({"$ref": "#/x"})), "references"),
            (
                object(json!({"properties": {"a": {"type": ["string", "null"]}}})),
                "union types",
            ),
            (
                object(json!({"properties": {"a": {"type": "string", "pattern": "x"}}})),
                "pattern",
            ),
            (
                object(json!({"properties": {"a": {"type": "string", "format": "email"}}})),
                "format",
            ),
            (
                object(json!({"properties": {"a": {"type": "integer", "maxLength": 3}}})),
                "keyword of another type",
            ),
            (
                object(json!({"properties": {"a": {"type": "array"}}})),
                "array without items",
            ),
            (
                object(json!({"properties": {"a": {"type": "object", "properties": {}}}})),
                "nested object without additionalProperties",
            ),
            (
                object(json!({"required": ["missing"]})),
                "required but not a property",
            ),
            (
                object(json!({"properties": {"a": {"type": "string", "enum": []}}})),
                "empty enum",
            ),
            (
                object(json!({"properties": {"a": {"type": "string", "maxLength": -1}}})),
                "negative length",
            ),
            (
                object(json!({"properties": {"a": {"description": "no type"}}})),
                "no type",
            ),
            (json!({"type": "string"}), "root not an object"),
            (json!(true), "boolean schema"),
        ] {
            assert!(
                ArgumentSchema::new(schema.clone()).is_err(),
                "{why}: {schema}"
            );
        }
    }
}

#[cfg(test)]
mod review_tests {
    use super::*;
    use serde_json::json;

    /// M5 T5.11 (Silviu, 17 Nov 2026): an MCP tool's schema is closed at review to the
    /// arguments it declares, keeping its descriptions; purely descriptive keywords go.
    #[test]
    fn an_mcp_schema_is_closed_to_its_declared_arguments() {
        let server = json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "type": "object",
            "properties": {
                "query": {"type": "string", "description": "What to look for", "default": "", "examples": ["x"]},
                "filter": {
                    "type": "object",
                    "properties": {"language": {"type": "string"}},
                    "additionalProperties": true
                },
                "tags": {"type": "array", "items": {"type": "object", "properties": {"name": {"type": "string"}}}}
            },
            "required": ["query"]
        });
        let closed = close_for_review(&server).expect("closed");
        assert_eq!(closed["additionalProperties"], false);
        assert_eq!(
            closed["properties"]["filter"]["additionalProperties"],
            false
        );
        assert_eq!(
            closed["properties"]["tags"]["items"]["additionalProperties"],
            false
        );
        assert_eq!(closed["required"], json!(["query"]));
        assert_eq!(
            closed["properties"]["query"]["description"],
            "What to look for"
        );
        assert!(closed.get("$schema").is_none());
        assert!(closed["properties"]["query"].get("default").is_none());
        assert!(closed["properties"]["query"].get("examples").is_none());
        // The closed schema is inside the subset, and refuses an argument it does not name.
        let schema = ArgumentSchema::new(closed).expect("in the subset");
        assert!(schema.validate(&json!({"query": "x"})).is_ok());
        assert!(
            schema
                .validate(&json!({"query": "x", "to": "elsewhere"}))
                .is_err()
        );
    }

    /// A constraint Delego does not check makes the tool unreviewable, with the reason: it is
    /// never dropped, so nothing looks checked that is not.
    #[test]
    fn an_mcp_schema_with_constraints_delego_does_not_check_is_refused() {
        for (schema, keyword) in [
            (
                json!({"type": "object", "properties": {"q": {"type": "string", "pattern": "^a"}}}),
                "pattern",
            ),
            (
                json!({"type": "object", "properties": {"q": {"type": "string", "format": "uri"}}}),
                "format",
            ),
            (
                json!({"type": "object", "properties": {"q": {"oneOf": [{"type": "string"}]}}}),
                "type",
            ),
            (
                json!({"type": "object", "properties": {"q": {"$ref": "#/definitions/x"}}}),
                "type",
            ),
            (json!({"type": "string"}), "object"),
            (json!({"properties": {}}), "object"),
        ] {
            let reason = close_for_review(&schema).expect_err("refused");
            assert!(reason.contains(keyword), "{reason} should name {keyword}");
        }
    }
}

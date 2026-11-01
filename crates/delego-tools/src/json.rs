//! Strict JSON for tool-call arguments.
//!
//! RFC 8785 requires I-JSON input, which has no duplicate member names. `serde_json::Value`
//! silently keeps the last duplicate (verified at T0.5): `{"to":"a","to":"b"}` becomes
//! `{"to":"b"}`, so a component reading the text differently would see another action than the
//! one digested and approved. This parser rejects duplicates (compared after unescaping),
//! trailing content and non-finite numbers.

use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use std::fmt;

/// Parses `text` as one JSON value, rejecting duplicate member names.
pub fn parse_strict(text: &str) -> Result<Value, String> {
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let value = StrictValue
        .deserialize(&mut deserializer)
        .map_err(|error| error.to_string())?;
    deserializer.end().map_err(|error| error.to_string())?;
    Ok(value)
}

struct StrictValue;

impl<'de> DeserializeSeed<'de> for StrictValue {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for StrictValue {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Value, E> {
        Number::from_f64(value)
            .map(Value::Number)
            .ok_or_else(|| E::custom("non-finite number"))
    }

    fn visit_str<E>(self, value: &str) -> Result<Value, E> {
        Ok(Value::String(value.to_string()))
    }

    fn visit_string<E>(self, value: String) -> Result<Value, E> {
        Ok(Value::String(value))
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_none<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        StrictValue.deserialize(deserializer)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(StrictValue)? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut members = Map::new();
        while let Some(name) = map.next_key::<String>()? {
            if members.contains_key(&name) {
                return Err(de::Error::custom(format!("duplicate member name `{name}`")));
            }
            let value = map.next_value_seed(StrictValue)?;
            members.insert(name, value);
        }
        Ok(Value::Object(members))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ordinary_json_parses_like_serde_json() {
        let text = r#"{"to":"ops@example.test","n":[1,-2,3.5,null,true],"nested":{"a":{}}}"#;
        assert_eq!(
            parse_strict(text),
            Ok(serde_json::from_str::<Value>(text).expect("valid"))
        );
        assert_eq!(parse_strict(" 42 "), Ok(json!(42)));
    }

    #[test]
    fn duplicate_member_names_are_rejected_at_every_depth() {
        for text in [
            r#"{"to":"a","to":"b"}"#,
            r#"{"x":{"to":"a","to":"a"}}"#,
            r#"[{"k":1,"k":2}]"#,
            // The same name once escaped: duplicates are compared after unescaping.
            r#"{"to":"a","to":"b"}"#,
        ] {
            let error = parse_strict(text).expect_err(text);
            assert!(error.contains("duplicate member name"), "{text}: {error}");
        }
        assert!(
            parse_strict(r#"{"to":"a","To":"b"}"#).is_ok(),
            "names are case-sensitive"
        );
    }

    #[test]
    fn trailing_content_and_invalid_json_are_rejected() {
        for text in [
            "",
            "{",
            r#"{"a":1} {"a":2}"#,
            r#"{"a":1},"#,
            "NaN",
            "[1,]",
            "{'a':1}",
        ] {
            assert!(parse_strict(text).is_err(), "{text:?}");
        }
    }
}

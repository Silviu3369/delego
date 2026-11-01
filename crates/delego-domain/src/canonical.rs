//! RFC 8785 JSON Canonicalization Scheme (JCS), and Delego's safe-number rule.
//!
//! [`to_canonical_string`] is plain RFC 8785 for any JSON value: no whitespace, object members
//! sorted by UTF-16 code units, strings and numbers serialized as ECMAScript does.
//!
//! Delego additionally requires that every number in digested arguments lies within
//! ±(2^53 − 1) (architecture.md §8.3, "Safe numbers"): beyond that, RFC 8785's double-precision
//! numbers lose precision and two different values could share a digest. [`CanonicalArgs`] can
//! only be built from a value that satisfies the rule.

use serde_json::{Map, Number, Value};
use std::fmt;

/// 2^53 − 1: every integer up to this magnitude is exactly representable as an IEEE-754 double.
pub const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

/// A value that cannot be canonicalized or digested.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CanonicalError {
    /// NaN or an infinity (RFC 8785 §3.2.2.3 requires an error).
    NonFiniteNumber { pointer: String },
    /// A number outside ±(2^53 − 1), rejected by Delego's safe-number rule.
    UnsafeNumber { pointer: String },
}

impl fmt::Display for CanonicalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CanonicalError::NonFiniteNumber { pointer } => {
                write!(f, "number at `{pointer}` is not finite")
            }
            CanonicalError::UnsafeNumber { pointer } => write!(
                f,
                "number at `{pointer}` is outside ±{MAX_SAFE_INTEGER}; send it as a string"
            ),
        }
    }
}

impl std::error::Error for CanonicalError {}

/// Tool arguments that satisfy the safe-number rule, with their canonical form computed once.
///
/// Invariant: `canonical` is the RFC 8785 serialization of `value`, and every number in
/// `value` is within ±(2^53 − 1).
#[derive(Clone, Debug, PartialEq)]
pub struct CanonicalArgs {
    value: Value,
    canonical: String,
}

impl CanonicalArgs {
    /// Checks the safe-number rule, then canonicalizes.
    pub fn new(value: Value) -> Result<Self, CanonicalError> {
        check_safe_numbers(&value)?;
        let canonical = to_canonical_string(&value)?;
        Ok(CanonicalArgs { value, canonical })
    }

    /// The arguments as given.
    pub fn value(&self) -> &Value {
        &self.value
    }

    /// The RFC 8785 serialization of the arguments.
    pub fn canonical(&self) -> &str {
        &self.canonical
    }
}

/// Rejects any number outside ±(2^53 − 1) and any non-finite number, naming its location as a
/// JSON Pointer (RFC 6901).
pub fn check_safe_numbers(value: &Value) -> Result<(), CanonicalError> {
    check_safe_numbers_at(value, &mut String::new())
}

fn check_safe_numbers_at(value: &Value, pointer: &mut String) -> Result<(), CanonicalError> {
    match value {
        Value::Number(number) => check_safe_number(number, pointer),
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                let length = pointer.len();
                pointer.push('/');
                pointer.push_str(&index.to_string());
                check_safe_numbers_at(item, pointer)?;
                pointer.truncate(length);
            }
            Ok(())
        }
        Value::Object(map) => {
            for (key, item) in map {
                let length = pointer.len();
                pointer.push('/');
                pointer.push_str(&key.replace('~', "~0").replace('/', "~1"));
                check_safe_numbers_at(item, pointer)?;
                pointer.truncate(length);
            }
            Ok(())
        }
        Value::Null | Value::Bool(_) | Value::String(_) => Ok(()),
    }
}

fn check_safe_number(number: &Number, pointer: &str) -> Result<(), CanonicalError> {
    let safe = if let Some(unsigned) = number.as_u64() {
        unsigned <= MAX_SAFE_INTEGER
    } else if let Some(signed) = number.as_i64() {
        signed.unsigned_abs() <= MAX_SAFE_INTEGER
    } else {
        match number.as_f64() {
            Some(float) if float.is_finite() => float.abs() <= MAX_SAFE_INTEGER as f64,
            _ => {
                return Err(CanonicalError::NonFiniteNumber {
                    pointer: pointer.to_string(),
                });
            }
        }
    };
    if safe {
        Ok(())
    } else {
        Err(CanonicalError::UnsafeNumber {
            pointer: pointer.to_string(),
        })
    }
}

/// The RFC 8785 canonical serialization of `value`.
pub fn to_canonical_string(value: &Value) -> Result<String, CanonicalError> {
    let mut out = String::new();
    write_value(value, &mut out, &mut String::new())?;
    Ok(out)
}

/// A JSON string literal (with quotes) serialized as RFC 8785 requires. For code that writes a
/// canonical document field by field.
pub fn canonical_string_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    write_string(text, &mut out);
    out
}

fn write_value(
    value: &Value,
    out: &mut String,
    pointer: &mut String,
) -> Result<(), CanonicalError> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => match number.as_f64() {
            Some(float) => out.push_str(&format_number(float).ok_or_else(|| {
                CanonicalError::NonFiniteNumber {
                    pointer: pointer.clone(),
                }
            })?),
            None => {
                return Err(CanonicalError::NonFiniteNumber {
                    pointer: pointer.clone(),
                });
            }
        },
        Value::String(text) => write_string(text, out),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                let length = pointer.len();
                pointer.push('/');
                pointer.push_str(&index.to_string());
                write_value(item, out, pointer)?;
                pointer.truncate(length);
            }
            out.push(']');
        }
        Value::Object(map) => write_object(map, out, pointer)?,
    }
    Ok(())
}

/// Members sorted by the UTF-16 code units of their names (RFC 8785 §3.2.3), not by UTF-8
/// bytes: the two orders differ for characters above U+FFFF.
fn write_object(
    map: &Map<String, Value>,
    out: &mut String,
    pointer: &mut String,
) -> Result<(), CanonicalError> {
    let mut members: Vec<(&String, &Value)> = map.iter().collect();
    members.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
    out.push('{');
    for (index, (key, item)) in members.into_iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write_string(key, out);
        out.push(':');
        let length = pointer.len();
        pointer.push('/');
        pointer.push_str(&key.replace('~', "~0").replace('/', "~1"));
        write_value(item, out, pointer)?;
        pointer.truncate(length);
    }
    out.push('}');
    Ok(())
}

/// RFC 8785 §3.2.2.2: escape `"` and `\`, use the short escapes for the five predefined
/// control characters and `\u00hh` (lowercase) for the other C0 controls, and write everything
/// else as is. Rust strings cannot hold lone surrogates, so that error case cannot occur.
fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{0c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Splits Rust's `{:e}` output (`"1.2345e-7"`, `"5e300"`) into its digits and exponent.
fn split_scientific(scientific: &str) -> (String, i32) {
    let (mantissa, exponent) = scientific
        .split_once('e')
        .expect("`{:e}` always writes an exponent");
    let digits = mantissa.chars().filter(|c| *c != '.').collect();
    let exponent = exponent
        .parse()
        .expect("`{:e}` writes the exponent as a decimal integer");
    (digits, exponent)
}

/// Adds one to the last digit of a decimal digit string. `None` when the carry would make the
/// string longer (`"999"`).
fn increment_digits(digits: &str) -> Option<String> {
    let mut bytes = digits.as_bytes().to_vec();
    for byte in bytes.iter_mut().rev() {
        if *byte == b'9' {
            *byte = b'0';
        } else {
            *byte += 1;
            return String::from_utf8(bytes).ok();
        }
    }
    None
}

/// The shortest digit string and decimal exponent for a positive finite double, as ECMAScript
/// chooses them.
///
/// Rust's `{:e}` yields the shortest digits that convert back to `x` and, among those, the
/// closest to `x`. ECMA-262 "Note 2", which RFC 8785 requires, adds one rule: when `x` lies
/// exactly halfway between two such candidates, take the one with an even last digit. Rust
/// rounds that tie up (RFC 8785 Appendix B, note 4: 1424953923781206.25 must give
/// `1424953923781206.2`, Rust gives `.3`), so ties are detected and corrected here.
fn shortest_digits(x: f64) -> (String, i32) {
    let (digits, exponent) = split_scientific(&format!("{x:e}"));
    // The exact decimal expansion: a double has at most 767 significant digits, so 800 digits
    // after the point hold all of them, padded with zeros.
    let (exact, exact_exponent) = split_scientific(&format!("{x:.800e}"));
    if exact_exponent != exponent {
        return (digits, exponent);
    }
    let (head, rest) = exact.split_at(digits.len());
    let is_tie = rest.starts_with('5') && rest[1..].bytes().all(|b| b == b'0');
    if !is_tie {
        return (digits, exponent);
    }
    let lower = head.to_string();
    let Some(upper) = increment_digits(head) else {
        return (digits, exponent);
    };
    let even = if lower.ends_with(['0', '2', '4', '6', '8']) {
        lower
    } else {
        upper
    };
    // Only take the even candidate if it still converts back to exactly `x`.
    let places = exponent - (even.len() as i32 - 1);
    match format!("{even}e{places}").parse::<f64>() {
        Ok(back) if back == x => (even, exponent),
        _ => (digits, exponent),
    }
}

/// ECMAScript `Number::toString` for a finite double (ECMA-262 §7.1.12.1 with Note 2, as RFC
/// 8785 §3.2.2.3 requires). `None` for NaN and infinities.
fn format_number(x: f64) -> Option<String> {
    if !x.is_finite() {
        return None;
    }
    if x == 0.0 {
        // Both 0 and -0.
        return Some("0".to_string());
    }
    let (digits, exponent) = shortest_digits(x.abs());
    // ECMA-262 names: k digits, decimal point after position n.
    let k = digits.len() as i32;
    let n = exponent + 1;

    let mut out = String::new();
    if x < 0.0 {
        out.push('-');
    }
    if k <= n && n <= 21 {
        out.push_str(&digits);
        out.push_str(&"0".repeat((n - k) as usize));
    } else if 0 < n && n <= 21 {
        out.push_str(&digits[..n as usize]);
        out.push('.');
        out.push_str(&digits[n as usize..]);
    } else if -6 < n && n <= 0 {
        out.push_str("0.");
        out.push_str(&"0".repeat((-n) as usize));
        out.push_str(&digits);
    } else {
        out.push_str(&digits[..1]);
        if k > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if n - 1 < 0 { '-' } else { '+' });
        out.push_str(&(n - 1).abs().to_string());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn canonical(text: &str) -> String {
        to_canonical_string(&serde_json::from_str(text).expect("valid JSON")).expect("canonical")
    }

    /// RFC 8785 §3.2.2 input; §3.2.4 gives the exact canonical bytes.
    #[test]
    fn rfc8785_sample_produces_the_published_bytes() {
        // Written with Rust escapes so the JSON text keeps the RFC's own `\u` escapes.
        let input = concat!(
            "{\n",
            "  \"numbers\": [333333333.33333329, 1E30, 4.50,\n",
            "              2e-3, 0.000000000000000000000000001],\n",
            "  \"string\": \"\\u20ac$\\u000F\\u000aA'\\u0042\\u0022\\u005c\\\\\\\"\\/\",\n",
            "  \"literals\": [null, true, false]\n",
            "}"
        );
        assert!(input.contains("\\u20ac$") && input.contains("\\u005c\\\\\\\"\\/"));
        let expected_hex = "7b 22 6c 69 74 65 72 61 6c 73 22 3a 5b 6e 75 6c 6c 2c 74 72 \
            75 65 2c 66 61 6c 73 65 5d 2c 22 6e 75 6d 62 65 72 73 22 3a \
            5b 33 33 33 33 33 33 33 33 33 2e 33 33 33 33 33 33 33 2c 31 \
            65 2b 33 30 2c 34 2e 35 2c 30 2e 30 30 32 2c 31 65 2d 32 37 \
            5d 2c 22 73 74 72 69 6e 67 22 3a 22 e2 82 ac 24 5c 75 30 30 \
            30 66 5c 6e 41 27 42 5c 22 5c 5c 5c 5c 5c 22 2f 22 7d";
        let expected: Vec<u8> = expected_hex
            .split_whitespace()
            .map(|byte| u8::from_str_radix(byte, 16).expect("hex"))
            .collect();
        assert_eq!(canonical(input).into_bytes(), expected);
    }

    /// RFC 8785 §3.2.3 sorting test data and expected order.
    #[test]
    fn rfc8785_sorting_uses_utf16_code_units() {
        // Written with Rust escapes so the JSON text keeps the RFC's own `\u` escapes.
        let input = concat!(
            "{\n",
            "  \"\\u20ac\": \"Euro Sign\",\n",
            "  \"\\r\": \"Carriage Return\",\n",
            "  \"\\ufb33\": \"Hebrew Letter Dalet With Dagesh\",\n",
            "  \"1\": \"One\",\n",
            "  \"\\ud83d\\ude00\": \"Emoji: Grinning Face\",\n",
            "  \"\\u0080\": \"Control\",\n",
            "  \"\\u00f6\": \"Latin Small Letter O With Diaeresis\"\n",
            "}"
        );
        assert!(input.contains("\\ud83d\\ude00") && input.is_ascii());
        let output = canonical(input);
        let expected_order = [
            "Carriage Return",
            "One",
            "Control",
            "Latin Small Letter O With Diaeresis",
            "Euro Sign",
            "Emoji: Grinning Face",
            "Hebrew Letter Dalet With Dagesh",
        ];
        let positions: Vec<usize> = expected_order
            .iter()
            .map(|value| output.find(value).expect("value present"))
            .collect();
        assert!(positions.windows(2).all(|w| w[0] < w[1]), "{output}");
    }

    /// RFC 8785 Appendix B: IEEE-754 bit patterns and their JSON form.
    #[test]
    fn rfc8785_number_samples() {
        let samples: &[(u64, &str)] = &[
            (0x0000000000000000, "0"),
            (0x8000000000000000, "0"),
            (0x0000000000000001, "5e-324"),
            (0x8000000000000001, "-5e-324"),
            (0x7fefffffffffffff, "1.7976931348623157e+308"),
            (0xffefffffffffffff, "-1.7976931348623157e+308"),
            (0x4340000000000000, "9007199254740992"),
            (0xc340000000000000, "-9007199254740992"),
            (0x4430000000000000, "295147905179352830000"),
            (0x44b52d02c7e14af5, "9.999999999999997e+22"),
            (0x44b52d02c7e14af6, "1e+23"),
            (0x44b52d02c7e14af7, "1.0000000000000001e+23"),
            (0x444b1ae4d6e2ef4e, "999999999999999700000"),
            (0x444b1ae4d6e2ef4f, "999999999999999900000"),
            (0x444b1ae4d6e2ef50, "1e+21"),
            (0x3eb0c6f7a0b5ed8c, "9.999999999999997e-7"),
            (0x3eb0c6f7a0b5ed8d, "0.000001"),
            (0x41b3de4355555553, "333333333.3333332"),
            (0x41b3de4355555554, "333333333.33333325"),
            (0x41b3de4355555555, "333333333.3333333"),
            (0x41b3de4355555556, "333333333.3333334"),
            (0x41b3de4355555557, "333333333.33333343"),
            (0xbecbf647612f3696, "-0.0000033333333333333333"),
            (0x43143ff3c1cb0959, "1424953923781206.2"),
        ];
        for (bits, expected) in samples {
            let value = f64::from_bits(*bits);
            assert_eq!(
                format_number(value).as_deref(),
                Some(*expected),
                "bits {bits:016x}"
            );
        }
        assert_eq!(format_number(f64::from_bits(0x7fffffffffffffff)), None);
        assert_eq!(format_number(f64::from_bits(0x7ff0000000000000)), None);
        assert_eq!(format_number(f64::NEG_INFINITY), None);
    }

    /// Samples from V8's `JSON.stringify`, the reference RFC 8785 suggests (generated by
    /// `tools/jcs-v8-samples/gen.mjs`). A one-off comparison on 1,016,384 doubles found no
    /// difference (docs/sources.md); this file keeps a regression set in CI without Node.
    #[test]
    fn numbers_match_v8_samples() {
        let samples = include_str!("../tests/data/jcs-v8-numbers.txt");
        let mut checked = 0;
        for line in samples.lines().filter(|l| !l.starts_with('#')) {
            let (bits, expected) = line.split_once(' ').expect("`<bits> <json>` per line");
            let value = f64::from_bits(u64::from_str_radix(bits, 16).expect("hex bits"));
            assert_eq!(
                format_number(value).as_deref(),
                Some(expected),
                "bits {bits}"
            );
            checked += 1;
        }
        assert!(checked > 4000, "only {checked} samples");
    }

    #[test]
    fn control_characters_use_the_rfc_escapes() {
        let text: String = (0u32..0x20)
            .map(|c| char::from_u32(c).expect("valid"))
            .collect();
        let literal = canonical_string_literal(&text);
        assert_eq!(
            literal,
            "\"\\u0000\\u0001\\u0002\\u0003\\u0004\\u0005\\u0006\\u0007\\b\\t\\n\\u000b\\f\\r\
             \\u000e\\u000f\\u0010\\u0011\\u0012\\u0013\\u0014\\u0015\\u0016\\u0017\\u0018\
             \\u0019\\u001a\\u001b\\u001c\\u001d\\u001e\\u001f\""
        );
        assert_eq!(canonical_string_literal("a\"b\\c/é€"), "\"a\\\"b\\\\c/é€\"");
    }

    #[test]
    fn nested_objects_are_sorted_and_arrays_keep_their_order() {
        assert_eq!(
            canonical(r#"{"b": [3, {"z": 1, "a": 2}, 1], "a": {"y": null, "x": true}}"#),
            r#"{"a":{"x":true,"y":null},"b":[3,{"a":2,"z":1},1]}"#
        );
    }

    #[test]
    fn safe_number_rule_accepts_the_boundaries() {
        for value in [
            json!(9_007_199_254_740_991_u64),
            json!(-9_007_199_254_740_991_i64),
            json!(0.5),
            json!(-9_007_199_254_740_991.0),
            json!({"a": [1, 2.25, -3]}),
        ] {
            assert_eq!(check_safe_numbers(&value), Ok(()), "{value}");
        }
    }

    #[test]
    fn safe_number_rule_rejects_values_beyond_the_boundaries_and_names_them() {
        let cases = [
            (json!(9_007_199_254_740_992_u64), ""),
            (json!(-9_007_199_254_740_992_i64), ""),
            (json!(u64::MAX), ""),
            (json!(1e300), ""),
            (
                json!({"amount": {"cents": 9_007_199_254_740_993_u64}}),
                "/amount/cents",
            ),
            (json!({"a/b": [0, {"c~d": 1e16}]}), "/a~1b/1/c~0d"),
        ];
        for (value, pointer) in cases {
            assert_eq!(
                check_safe_numbers(&value),
                Err(CanonicalError::UnsafeNumber {
                    pointer: pointer.to_string()
                }),
                "{value}"
            );
            assert!(CanonicalArgs::new(value).is_err());
        }
    }

    #[test]
    fn canonical_args_keep_value_and_canonical_form() {
        let args = CanonicalArgs::new(json!({"to": "a@example.test", "n": 2})).expect("safe");
        assert_eq!(args.canonical(), r#"{"n":2,"to":"a@example.test"}"#);
        assert_eq!(args.value(), &json!({"n": 2, "to": "a@example.test"}));
    }

    // ---- property tests ----

    /// JSON values whose numbers are all within the safe range: integers of any size up to the
    /// boundary, floats of every magnitude below it, and strings over the whole of Unicode.
    fn safe_value() -> impl Strategy<Value = Value> {
        let max = MAX_SAFE_INTEGER as i64;
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            (-max..=max).prop_map(|n| json!(n)),
            (-1e15f64..1e15f64).prop_map(|f| json!(f)),
            (-1e-3f64..1e-3f64).prop_map(|f| json!(f)),
            any::<String>().prop_map(Value::String),
        ];
        leaf.prop_recursive(4, 48, 6, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
                prop::collection::btree_map(any::<String>(), inner, 0..6)
                    .prop_map(|map| Value::Object(map.into_iter().collect())),
            ]
        })
    }

    /// Writes `value` as valid JSON that differs from the canonical form wherever JSON allows:
    /// members in reverse order, whitespace between every token, numbers in exponent notation.
    fn write_noisy(value: &Value, out: &mut String) {
        match value {
            Value::Number(number) => {
                let float = number.as_f64().expect("finite");
                out.push_str(&format!(" {float:e} "));
            }
            Value::Array(items) => {
                out.push_str("[ \n");
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push_str(" ,\t");
                    }
                    write_noisy(item, out);
                }
                out.push_str("\n ]");
            }
            Value::Object(map) => {
                out.push_str("{\r\n ");
                let members: Vec<_> = map.iter().collect();
                for (index, (key, item)) in members.iter().rev().enumerate() {
                    if index > 0 {
                        out.push_str(" , ");
                    }
                    out.push_str(&serde_json::to_string(key).expect("string"));
                    out.push_str(" :\t");
                    write_noisy(item, out);
                }
                out.push_str(" }");
            }
            other => out.push_str(&serde_json::to_string(other).expect("leaf")),
        }
    }

    proptest! {
        #[test]
        fn key_order_whitespace_and_number_notation_do_not_change_the_canonical_form(value in safe_value()) {
            let mut noisy = String::new();
            write_noisy(&value, &mut noisy);
            let reparsed: Value = serde_json::from_str(&noisy).expect("noisy JSON is valid");
            prop_assert_eq!(to_canonical_string(&reparsed), to_canonical_string(&value));
        }

        #[test]
        fn canonicalization_is_idempotent(value in safe_value()) {
            let once = to_canonical_string(&value).expect("canonical");
            let reparsed: Value = serde_json::from_str(&once).expect("canonical output is JSON");
            prop_assert_eq!(to_canonical_string(&reparsed).expect("canonical"), once);
        }

        #[test]
        fn number_serialization_round_trips_to_the_same_double(bits in any::<u64>()) {
            let value = f64::from_bits(bits);
            prop_assume!(value.is_finite());
            let text = format_number(value).expect("finite");
            let back: f64 = text.parse().expect("number syntax");
            prop_assert!(back == value, "{} -> {} -> {}", value, text, back);
        }
    }
}

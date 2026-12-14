//! Exact receipt serialization gate. Values come from the human M4 motion receipt,
//! not approximate visual tolerances or a regenerated game-data fixture.
use serde_json::{Number, Value};

const RECEIPT_FLOAT_TOKENS: [&str; 8] = [
    "0.21000000000000002",
    "0.24000000000000002",
    "1.3800000000000001",
    "0.42000000000000004",
    "1.6500000000000001",
    "0.48000000000000004",
    "1.9200000000000002",
    "2.4599999999999986",
];

#[test]
fn actual_motion_receipt_float_tokens_round_trip_with_exact_bits() {
    let expected: Vec<f64> = RECEIPT_FLOAT_TOKENS
        .iter()
        .map(|token| token.parse().unwrap())
        .collect();
    let serialized = serde_json::to_vec(&expected).unwrap();
    let actual: Vec<f64> = serde_json::from_slice(&serialized).unwrap();
    let differences: Vec<_> = expected
        .iter()
        .zip(&actual)
        .enumerate()
        .filter(|(_, (expected, actual))| expected.to_bits() != actual.to_bits())
        .map(|(i, (expected, actual))| {
            format!(
                "{}: expected {} bits {:016x}; parsed {} bits {:016x}",
                RECEIPT_FLOAT_TOKENS[i],
                expected,
                expected.to_bits(),
                actual,
                actual.to_bits()
            )
        })
        .collect();
    assert!(
        differences.is_empty(),
        "Exact motion receipt round-trip changed {} of 8 values:\n{}",
        differences.len(),
        differences.join("\n")
    );
}

// This test's expected Value must not be initialized by the same float parser
// being tested. Keep each lexical floating token as a string during JSON syntax
// parsing, then construct its Number with Rust's decimal->f64 parser. Integers,
// strings, arrays, keys and booleans remain the original receipt data.
fn receipt_with_exact_lexical_floats(bytes: &[u8]) -> Value {
    const TAG: &str = "__d2r_receipt_exact_float__";
    let _: Value = serde_json::from_slice(bytes).expect("Receipt must be valid JSON");
    assert!(!bytes.windows(TAG.len()).any(|s| s == TAG.as_bytes()));
    let mut tagged = Vec::with_capacity(bytes.len());
    let (mut at, mut in_string, mut escaped) = (0, false, false);
    while at < bytes.len() {
        let byte = bytes[at];
        if in_string {
            tagged.push(byte);
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            at += 1;
        } else if byte == b'"' {
            in_string = true;
            tagged.push(byte);
            at += 1;
        } else if byte == b'-' || byte.is_ascii_digit() {
            let start = at;
            while at < bytes.len()
                && matches!(bytes[at], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
            {
                at += 1;
            }
            let token = &bytes[start..at];
            if token.iter().any(|b| matches!(b, b'.' | b'e' | b'E')) {
                tagged.extend_from_slice(b"{\"__d2r_receipt_exact_float__\":");
                tagged.extend_from_slice(
                    &serde_json::to_vec(std::str::from_utf8(token).unwrap()).unwrap(),
                );
                tagged.push(b'}');
            } else {
                tagged.extend_from_slice(token);
            }
        } else {
            tagged.push(byte);
            at += 1;
        }
    }
    fn restore(value: &mut Value) {
        if let Some(object) = value.as_object() {
            if object.len() == 1 {
                if let Some(token) = object.get("__d2r_receipt_exact_float__") {
                    let exact: f64 = token.as_str().unwrap().parse().unwrap();
                    *value = Value::Number(Number::from_f64(exact).unwrap());
                    return;
                }
            }
        }
        match value {
            Value::Object(object) => object.values_mut().for_each(restore),
            Value::Array(array) => array.iter_mut().for_each(restore),
            _ => {}
        }
    }
    let mut exact: Value = serde_json::from_slice(&tagged).unwrap();
    restore(&mut exact);
    exact
}

fn float_differences(expected: &Value, actual: &Value, path: &str, differences: &mut Vec<String>) {
    match (expected, actual) {
        (Value::Number(left), Value::Number(right)) if left.is_f64() => {
            let (left, right) = (left.as_f64().unwrap(), right.as_f64().unwrap());
            if left.to_bits() != right.to_bits() {
                differences.push(format!(
                    "{path}: {left} [{:016x}] -> {right} [{:016x}]",
                    left.to_bits(),
                    right.to_bits()
                ));
            }
        }
        (Value::Array(left), Value::Array(right)) => {
            assert_eq!(left.len(), right.len());
            for (i, (left, right)) in left.iter().zip(right).enumerate() {
                float_differences(left, right, &format!("{path}/{i}"), differences);
            }
        }
        (Value::Object(left), Value::Object(right)) => {
            assert_eq!(left.len(), right.len());
            for (name, left) in left {
                float_differences(left, &right[name], &format!("{path}/{name}"), differences);
            }
        }
        _ => assert_eq!(expected, actual, "Receipt structure changed at {path}"),
    }
}

#[test]
#[ignore = "Requires explicit local human receipt snapshot in D2R_JSON_ROUNDTRIP_RECEIPT; no original data embedded"]
fn whole_actual_motion_profile_value_round_trips_exactly() {
    let path =
        std::env::var("D2R_JSON_ROUNDTRIP_RECEIPT").expect("Explicit receipt snapshot required");
    let bytes = std::fs::read(path).unwrap();
    assert!(bytes.len() < 2 * 1024 * 1024, "Receipt size limit");
    let text = std::str::from_utf8(&bytes).unwrap();
    for token in RECEIPT_FLOAT_TOKENS {
        assert!(
            text.contains(token),
            "Actual receipt lacks regression token {token}"
        );
    }
    let receipt = receipt_with_exact_lexical_floats(&bytes);
    let expected = receipt
        .get("live_motion_control")
        .expect("Actual motion profile required")
        .clone();
    assert_eq!(expected["samples"].as_array().unwrap().len(), 30);
    let serialized = serde_json::to_vec_pretty(&expected).unwrap();
    let actual: Value = serde_json::from_slice(&serialized).unwrap();
    let mut differences = vec![];
    float_differences(&expected, &actual, "/live_motion_control", &mut differences);
    assert!(
        differences.is_empty(),
        "Exact whole motion profile changed {} floating values:\n{}",
        differences.len(),
        differences.join("\n")
    );
    assert_eq!(
        expected, actual,
        "Whole motion profile Value differs after JSON round-trip"
    );
}

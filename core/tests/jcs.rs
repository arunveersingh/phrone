//! specs/C1 R1: canonical JSON is RFC 8785 (JCS).
//!
//! Every expected string below is taken from RFC 8785 or follows directly from
//! the ECMAScript Number-to-String rule that RFC 8785 §3.2.2.3 adopts. The
//! Appendix B values were cross-checked against an independent implementation
//! of that rule before being written down.

mod common;

use phrone_core::jcs::{canonical, is_canonical};
use proptest::prelude::*;
use serde_json::{Value, json};

fn canon_str(v: &Value) -> String {
    String::from_utf8(canonical(v)).expect("JCS output is UTF-8 (RFC 8785 §3.2.4)")
}

/// Parse JSON text with serde_json, then canonicalise.
fn canon_text(text: &str) -> String {
    let v: Value = serde_json::from_str(text).expect("valid JSON input");
    canon_str(&v)
}

fn num_from_bits(bits: u64) -> Value {
    let x = f64::from_bits(bits);
    assert!(x.is_finite());
    Value::from(x)
}

// ---------------------------------------------------------------------------
// RFC 8785 §3.2.4: the complete worked example (numbers, string, literals).
// ---------------------------------------------------------------------------

#[test]
fn rfc8785_s3_2_4_full_example() {
    let input = r#"{
      "numbers": [333333333.33333329, 1E30, 4.50, 2e-3, 0.000000000000000000000000001],
      "string": "\u20ac$\u000F\u000aA'\u0042\u0022\u005c\\\"\/",
      "literals": [null, true, false]
    }"#;
    let expected = "{\"literals\":[null,true,false],\
\"numbers\":[333333333.3333333,1e+30,4.5,0.002,1e-27],\
\"string\":\"\u{20ac}$\\u000f\\nA'B\\\"\\\\\\\\\\\"/\"}";
    assert_eq!(canon_text(input), expected);
}

// ---------------------------------------------------------------------------
// RFC 8785 §3.2.3: property sorting by UTF-16 code units.
// ---------------------------------------------------------------------------

#[test]
fn rfc8785_s3_2_3_sorting_example_utf16_order() {
    // The RFC's sorting example. In UTF-16 the emoji U+1F600 is the surrogate
    // pair D83D DE00, which sorts BEFORE U+FB33 even though its code point is
    // larger: sorting by code point or by UTF-8 bytes would get this wrong.
    let input = r#"{
      "\u20ac": "Euro Sign",
      "\r": "Carriage Return",
      "\ufb33": "Hebrew Letter Dalet With Dagesh",
      "1": "One",
      "\ud83d\ude00": "Emoji: Grinning Face",
      "\u0080": "Control",
      "\u00f6": "Latin Small Letter O With Diaeresis"
    }"#;
    let expected = concat!(
        "{",
        "\"\\r\":\"Carriage Return\",",
        "\"1\":\"One\",",
        "\"\u{0080}\":\"Control\",",
        "\"\u{00f6}\":\"Latin Small Letter O With Diaeresis\",",
        "\"\u{20ac}\":\"Euro Sign\",",
        "\"\u{1f600}\":\"Emoji: Grinning Face\",",
        "\"\u{fb33}\":\"Hebrew Letter Dalet With Dagesh\"",
        "}"
    );
    assert_eq!(canon_text(input), expected);
}

#[test]
fn rfc8785_s3_2_3_keys_sorted_ascii_and_nested() {
    // §3.2.3: sorting applies recursively to every nested object; array order
    // is preserved.
    let v = json!({"b": 1, "a": {"z": [3, 1, 2], "y": {"d": null, "c": true}}, "A": "x"});
    assert_eq!(
        canon_str(&v),
        r#"{"A":"x","a":{"y":{"c":true,"d":null},"z":[3,1,2]},"b":1}"#
    );
}

#[test]
fn rfc8785_s3_2_3_prefix_key_sorts_first() {
    // Shorter string that is a prefix of another sorts first (code-unit compare).
    let v = json!({"ab": 2, "a": 1, "abc": 3, "b": 4});
    assert_eq!(canon_str(&v), r#"{"a":1,"ab":2,"abc":3,"b":4}"#);
}

// ---------------------------------------------------------------------------
// RFC 8785 §3.2.2.2: string serialisation (ECMAScript JSON.stringify rules).
// ---------------------------------------------------------------------------

#[test]
fn rfc8785_s3_2_2_2_short_escapes() {
    let v = Value::String("\u{8}\t\n\u{c}\r\"\\".to_string());
    assert_eq!(canon_str(&v), r#""\b\t\n\f\r\"\\""#);
}

#[test]
fn rfc8785_s3_2_2_2_other_controls_are_lowercase_u00xx() {
    let v = Value::String("\u{0}\u{1}\u{f}\u{1f}".to_string());
    assert_eq!(canon_str(&v), r#""\u0000\u0001\u000f\u001f""#);
}

#[test]
fn rfc8785_s3_2_2_2_solidus_and_non_ascii_unescaped() {
    // `/` is not escaped; non-ASCII (including U+007F and astral characters)
    // is emitted as raw UTF-8, never as \uXXXX.
    let v = Value::String("a/b \u{7f} \u{e9} \u{20ac} \u{1f600}".to_string());
    let out = canonical(&v);
    assert_eq!(out, "\"a/b \u{7f} \u{e9} \u{20ac} \u{1f600}\"".as_bytes());
}

#[test]
fn rfc8785_s3_2_2_2_escaped_input_is_unescaped_in_output() {
    // Input escapes that are not required by JCS are removed (§3.2.2.2).
    assert_eq!(canon_text(r#""\u0041\u00e9\/""#), "\"A\u{e9}/\"");
}

// ---------------------------------------------------------------------------
// RFC 8785 §3.2.2.3 and Appendix B: number serialisation (ECMAScript).
// ---------------------------------------------------------------------------

#[test]
fn rfc8785_s3_2_2_3_numbers_from_text() {
    let cases = [
        ("1e21", "1e+21"),
        ("1e20", "100000000000000000000"),
        ("1e-7", "1e-7"),
        ("0.000001", "0.000001"),
        ("333333333.33333329", "333333333.3333333"),
        ("1E30", "1e+30"),
        ("4.50", "4.5"),
        ("2e-3", "0.002"),
        ("0.000000000000000000000000001", "1e-27"),
        ("1.0", "1"),
        ("-1.5", "-1.5"),
        ("0", "0"),
        ("42", "42"),
        ("-7", "-7"),
    ];
    for (input, want) in cases {
        assert_eq!(canon_text(input), want, "input {input}");
    }
}

#[test]
fn rfc8785_s3_2_2_3_negative_zero_is_zero() {
    // §3.2.2.3: -0 serialises as 0.
    assert_eq!(canon_str(&Value::from(-0.0_f64)), "0");
    assert_eq!(canon_text("-0.0"), "0");
}

#[test]
fn rfc8785_appendix_b_number_samples() {
    // RFC 8785 Appendix B: IEEE 754 bit patterns and their JCS form.
    let cases: [(u64, &str); 24] = [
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
    for (bits, want) in cases {
        assert_eq!(canon_str(&num_from_bits(bits)), want, "bits {bits:#018x}");
    }
}

// ---------------------------------------------------------------------------
// RFC 8785 §3.2.1: no insignificant whitespace; literals.
// ---------------------------------------------------------------------------

#[test]
fn rfc8785_s3_2_1_nested_no_whitespace() {
    let input = r#"
      { "outer" : [ 1 , { "k" : [ ] , "j" : { } } , [ [ "x" ] ] ] ,
        "t" : true , "f" : false , "n" : null }
    "#;
    assert_eq!(
        canon_text(input),
        r#"{"f":false,"n":null,"outer":[1,{"j":{},"k":[]},[["x"]]],"t":true}"#
    );
}

#[test]
fn rfc8785_s3_2_1_scalars_at_top_level() {
    assert_eq!(canon_str(&Value::Null), "null");
    assert_eq!(canon_str(&json!(true)), "true");
    assert_eq!(canon_str(&json!(false)), "false");
    assert_eq!(canon_str(&json!([])), "[]");
    assert_eq!(canon_str(&json!({})), "{}");
    assert_eq!(canon_str(&json!("")), "\"\"");
}

// ---------------------------------------------------------------------------
// Idempotence and is_canonical.
// ---------------------------------------------------------------------------

#[test]
fn canonical_is_idempotent_on_rfc_example() {
    let input =
        r#"{"numbers":[333333333.33333329,1E30,4.50,2e-3],"b":{"y":1,"x":[{"q":"\u000F"}]}}"#;
    let once = canonical(&serde_json::from_str(input).expect("json"));
    let again = canonical(&serde_json::from_slice(&once).expect("canonical bytes are JSON"));
    assert_eq!(once, again);
}

#[test]
fn is_canonical_true_on_canonical_bytes() {
    assert!(is_canonical(br#"{"a":1,"b":[true,null,"x"]}"#));
    assert!(is_canonical(b"{}"));
    assert!(is_canonical(b"0.002"));
    let v = json!({"z": {"b": 2, "a": 1}, "\u{20ac}": "e", "\r": 1});
    assert!(is_canonical(&canonical(&v)));
}

#[test]
fn is_canonical_false_on_whitespace() {
    assert!(!is_canonical(br#"{"a": 1}"#));
    assert!(!is_canonical(br#"{"a":1} "#));
    assert!(!is_canonical(br#" {"a":1}"#));
    assert!(!is_canonical(b"[1, 2]"));
    assert!(!is_canonical(b"{\"a\":1}\n"));
}

#[test]
fn is_canonical_false_on_unsorted_keys() {
    assert!(!is_canonical(br#"{"b":1,"a":2}"#));
    assert!(!is_canonical(br#"{"a":{"d":1,"c":2}}"#));
    // UTF-16 order: U+1F600 (D83D..) must come before U+FB33.
    assert!(!is_canonical("{\"\u{fb33}\":1,\"\u{1f600}\":2}".as_bytes()));
}

#[test]
fn is_canonical_false_on_non_canonical_numbers_and_strings() {
    assert!(!is_canonical(b"1.0"));
    assert!(!is_canonical(b"1E30"));
    assert!(!is_canonical(b"4.50"));
    assert!(!is_canonical(br#""\u0041""#));
    assert!(!is_canonical(br#""a\/b""#));
    assert!(!is_canonical(br#""\u000F""#));
}

#[test]
fn is_canonical_false_on_invalid_json() {
    assert!(!is_canonical(b""));
    assert!(!is_canonical(b"{"));
    assert!(!is_canonical(b"{\"a\":1"));
    assert!(!is_canonical(&[0xff, 0xfe]));
}

// ---------------------------------------------------------------------------
// Property: canonical(parse(canonical(v))) == canonical(v), and is_canonical.
// ---------------------------------------------------------------------------

fn arb_json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        (prop::num::f64::POSITIVE
            | prop::num::f64::NEGATIVE
            | prop::num::f64::NORMAL
            | prop::num::f64::SUBNORMAL
            | prop::num::f64::ZERO)
            .prop_map(Value::from),
        prop::collection::vec(any::<char>(), 0..6)
            .prop_map(|cs| Value::String(cs.into_iter().collect())),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            prop::collection::vec(
                (
                    prop::collection::vec(any::<char>(), 0..4)
                        .prop_map(|cs| cs.into_iter().collect::<String>()),
                    inner
                ),
                0..4
            )
            .prop_map(|kvs| Value::Object(kvs.into_iter().collect())),
        ]
    })
}

proptest! {
    #![proptest_config(common::proptest_config(128))]

    #[test]
    fn prop_canonical_is_idempotent_and_recognised(v in arb_json()) {
        let once = canonical(&v);
        let reparsed: Value = serde_json::from_slice(&once)
            .map_err(|e| TestCaseError::fail(format!("not JSON: {e}")))?;
        prop_assert_eq!(&canonical(&reparsed), &once);
        prop_assert!(is_canonical(&once));
        // Any other serialisation of the same value (here: pretty-printed,
        // keys in serde_json's order) is not canonical.
        let pretty = serde_json::to_vec_pretty(&v).expect("serialise");
        if pretty != once {
            prop_assert!(!is_canonical(&pretty));
        }
    }
}

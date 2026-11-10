//! Canonical JSON, RFC 8785 (JCS) (specs/C1 R1; decision 006).

use serde_json::Value;

/// RFC 8785 bytes of `v`: keys sorted by UTF-16 code units, no whitespace,
/// JCS string escaping, ECMAScript number form.
pub fn canonical(v: &Value) -> Vec<u8> {
    // A serde_json::Value never holds a non-finite number, so this cannot fail.
    serde_jcs::to_vec(v).unwrap_or_else(|e| panic!("JCS of a JSON value failed: {e}"))
}

/// Whether `bytes` are already the canonical form of the JSON they encode.
pub fn is_canonical(bytes: &[u8]) -> bool {
    match serde_json::from_slice::<Value>(bytes) {
        Ok(v) => canonical(&v) == bytes,
        Err(_) => false,
    }
}

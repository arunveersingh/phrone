//! specs/D3 design §6 "Limits set by the implementer" (stated after the
//! mutation run): the behaviours of `phrone_core` that no test held.
//! - The 4 MiB bound is inclusive (`hookcfg::read_config`, `MAX_CONFIG`).
//! - Pointer escapes (R1, RFC 6901): every `~` must be followed by `0` or
//!   `1`, anywhere in the pointer.
//!
//! Written by the test author from the spec only.

use phrone_core::adapter::Mapping;
use phrone_core::hookcfg::{self, MAX_CONFIG};
use serde_json::{Value, json};

fn tmp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("phd3m-")
        .tempdir()
        .expect("temp dir")
}

// ---------------------------------------------------------------- 4 MiB bound

/// Design §6: a file of exactly 4 MiB (4,194,304 bytes) is read whole.
#[test]
fn max_config_is_4_mib() {
    assert_eq!(MAX_CONFIG, 4 * 1024 * 1024);
}

/// Design §6: the bound is inclusive: exactly `MAX_CONFIG` bytes are all
/// returned.
#[test]
fn read_config_exactly_max_is_read_whole() {
    let d = tmp();
    let p = d.path().join("settings.json");
    let n = usize::try_from(MAX_CONFIG).expect("fits");
    let mut bytes = vec![b' '; n];
    bytes[0] = b'{';
    bytes[n - 1] = b'}';
    std::fs::write(&p, &bytes).expect("write");
    let got = hookcfg::read_config(&p).expect("exactly MAX_CONFIG bytes must be read");
    assert_eq!(got.len(), n);
    assert_eq!(got, bytes);
}

/// Design §6: one byte more than `MAX_CONFIG` is an error.
#[test]
fn read_config_one_byte_over_max_is_an_error() {
    let d = tmp();
    let p = d.path().join("settings.json");
    let n = usize::try_from(MAX_CONFIG).expect("fits") + 1;
    std::fs::write(&p, vec![b' '; n]).expect("write");
    assert!(
        hookcfg::read_config(&p).is_err(),
        "MAX_CONFIG + 1 bytes must be refused"
    );
}

// ---------------------------------------------------------------- R1 pointers

/// The R1 example (exactly `adapters/claude-code.json`, R3).
fn r1_example() -> Value {
    json!({
        "v": 1,
        "host": "claude-code",
        "event": "/hook_event_name",
        "session": ["/session_id"],
        "project": ["env:CLAUDE_PROJECT_DIR", "/cwd"],
        "events": {
            "UserPromptSubmit": { "role": "owner", "text": ["/prompt"] },
            "Stop":             { "role": "agent", "text": ["/last_assistant_message"] }
        }
    })
}

fn with_event_pointer(p: &str) -> Value {
    let mut v = r1_example();
    v["event"] = json!(p);
    v
}

fn with_text_pointer(p: &str) -> Value {
    let mut v = r1_example();
    v["events"]["UserPromptSubmit"]["text"] = json!([p]);
    v
}

const BAD: [&str; 3] = ["/a~2", "/a~", "/abc~0~x"];
const GOOD: &str = "/a~0b~1c";

/// R1 + design §6: `/a~2`, `/a~`, `/abc~0~x` are invalid as the event pointer.
#[test]
fn r1_bad_escape_in_event_pointer_is_refused() {
    assert!(Mapping::parse(&r1_example().to_string()).is_ok());
    for p in BAD {
        assert!(
            Mapping::parse(&with_event_pointer(p).to_string()).is_err(),
            "event pointer {p:?} accepted"
        );
    }
}

/// R1 + design §6: the same pointers are invalid in a text source.
#[test]
fn r1_bad_escape_in_text_source_is_refused() {
    for p in BAD {
        assert!(
            Mapping::parse(&with_text_pointer(p).to_string()).is_err(),
            "text source {p:?} accepted"
        );
    }
}

/// R1 + design §6: `/a~0b~1c` is valid, as the event pointer and as a text
/// source.
#[test]
fn r1_valid_escapes_are_accepted() {
    let m = Mapping::parse(&with_event_pointer(GOOD).to_string());
    assert!(
        m.is_ok(),
        "event pointer {GOOD:?} refused: {m:?}",
        m = m.err()
    );
    let m = Mapping::parse(&with_text_pointer(GOOD).to_string());
    assert!(
        m.is_ok(),
        "text source {GOOD:?} refused: {m:?}",
        m = m.err()
    );
}

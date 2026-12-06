//! specs/D3 design §1.1, §7 (`core/tests/adapter.rs`): `phrone_core::adapter`.
//! Requirements covered: R1 (mapping format, strict parse), R2 (source
//! lists, text verbatim), R3 (the Claude Code mapping, on disk and built in),
//! R4 (capture mode derived: full / owner_only / unknown), R7 and R8 (each
//! `Unread` reason, in the design's check order, with the partial session and
//! project), R9 (unknown fields never change the result; proptest).
//! Decisions 033 §1–§5, 049, 058; harness spec §3 (L2 adapter contracts).
//!
//! Written by the test author from the spec only.

mod common;

use std::collections::BTreeMap;

use phrone_core::adapter::{self, CaptureMode, Mapping, Source, Unread};
use phrone_core::turnlog::Role;
use proptest::prelude::*;
use serde_json::{Value, json};

/// The R1 example, which R3 says is exactly `adapters/claude-code.json`.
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

fn parse(v: &Value) -> Result<Mapping, String> {
    Mapping::parse(&v.to_string())
}

fn cc() -> Mapping {
    parse(&r1_example()).expect("the R1 example parses")
}

/// A comparable form of `adapter::read`'s result.
#[derive(Debug, PartialEq, Eq, Clone)]
enum Got {
    Turn {
        role: &'static str,
        text: String,
        session_id: String,
        project: String,
    },
    Lost {
        reason: String,
        session_id: Option<String>,
        project: Option<String>,
    },
}

fn read_with(m: &Mapping, payload: &[u8], env: &BTreeMap<String, String>) -> Got {
    let get = |n: &str| env.get(n).cloned();
    match adapter::read(m, payload, &get) {
        Ok(t) => Got::Turn {
            role: t.role.as_str(),
            text: t.text,
            session_id: t.session_id,
            project: t.project,
        },
        // Design §1.1: `Partial { session_id, project }`, `None` when not resolved.
        Err((u, p)) => Got::Lost {
            reason: u.reason(),
            session_id: p.session_id,
            project: p.project,
        },
    }
}

fn read_json(m: &Mapping, payload: &Value, env: &[(&str, &str)]) -> Got {
    let env: BTreeMap<String, String> = env
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    read_with(m, payload.to_string().as_bytes(), &env)
}

fn reason(g: &Got) -> String {
    match g {
        Got::Lost { reason, .. } => reason.clone(),
        Got::Turn { .. } => panic!("expected a loss, got {g:?}"),
    }
}

// ---------------------------------------------------------------- R1, R3

/// R1: the example of R1 parses, with the fields it names.
#[test]
fn r1_example_parses_with_its_fields() {
    let m = cc();
    assert_eq!(m.host, "claude-code");
    assert_eq!(m.event, "/hook_event_name");
    assert_eq!(m.session.len(), 1);
    assert!(matches!(&m.session[0], Source::Pointer(p) if p == "/session_id"));
    assert_eq!(m.project.len(), 2);
    assert!(matches!(&m.project[0], Source::Env(n) if n == "CLAUDE_PROJECT_DIR"));
    assert!(matches!(&m.project[1], Source::Pointer(p) if p == "/cwd"));
    assert_eq!(
        m.events.keys().cloned().collect::<Vec<_>>(),
        vec!["Stop".to_string(), "UserPromptSubmit".to_string()]
    );
    let ups = &m.events["UserPromptSubmit"];
    assert_eq!(ups.role, Role::Owner);
    assert_eq!(ups.text.len(), 1);
    assert!(matches!(&ups.text[0], Source::Pointer(p) if p == "/prompt"));
    let stop = &m.events["Stop"];
    assert_eq!(stop.role, Role::Agent);
    assert!(matches!(&stop.text[0], Source::Pointer(p) if p == "/last_assistant_message"));
}

/// R1 / R11: `env_names` lists every `env:` name of the mapping.
#[test]
fn r1_env_names_lists_every_env_source() {
    assert_eq!(cc().env_names(), vec!["CLAUDE_PROJECT_DIR"]);
    let mut v = r1_example();
    v["session"] = json!(["env:SESS", "/session_id"]);
    v["events"]["UserPromptSubmit"]["text"] = json!(["/prompt", "env:PROMPT"]);
    let m = parse(&v).expect("parses");
    let mut names: Vec<String> = m.env_names().iter().map(|s| s.to_string()).collect();
    names.sort();
    assert_eq!(names, vec!["CLAUDE_PROJECT_DIR", "PROMPT", "SESS"]);
}

/// R1: every broken rule makes the mapping invalid (one case per rule).
#[test]
fn r1_rejects_each_broken_rule() {
    let base = r1_example();
    let with = |f: &dyn Fn(&mut Value)| {
        let mut v = base.clone();
        f(&mut v);
        v
    };
    let rm = |k: &'static str| {
        move |v: &mut Value| {
            v.as_object_mut().expect("object").remove(k);
        }
    };
    let cases: Vec<(&str, Value)> = vec![
        ("v missing", with(&rm("v"))),
        ("v is 2", with(&|v| v["v"] = json!(2))),
        ("v is a string", with(&|v| v["v"] = json!("1"))),
        ("host missing", with(&rm("host"))),
        ("host empty", with(&|v| v["host"] = json!(""))),
        (
            "host with a colon",
            with(&|v| v["host"] = json!("claude:code")),
        ),
        ("host not a string", with(&|v| v["host"] = json!(7))),
        ("event missing", with(&rm("event"))),
        (
            "event not a pointer",
            with(&|v| v["event"] = json!("hook_event_name")),
        ),
        ("event the empty pointer", with(&|v| v["event"] = json!(""))),
        (
            "event a list",
            with(&|v| v["event"] = json!(["/hook_event_name"])),
        ),
        ("session missing", with(&rm("session"))),
        ("session empty", with(&|v| v["session"] = json!([]))),
        (
            "session a string",
            with(&|v| v["session"] = json!("/session_id")),
        ),
        (
            "session source neither pointer nor env",
            with(&|v| v["session"] = json!(["session_id"])),
        ),
        (
            "session source the empty pointer",
            with(&|v| v["session"] = json!([""])),
        ),
        (
            "session source a number",
            with(&|v| v["session"] = json!([1])),
        ),
        ("project missing", with(&rm("project"))),
        ("project empty", with(&|v| v["project"] = json!([]))),
        ("events missing", with(&rm("events"))),
        ("events a list", with(&|v| v["events"] = json!([]))),
        (
            "role unknown",
            with(&|v| v["events"]["Stop"]["role"] = json!("boss")),
        ),
        (
            "role missing",
            with(&|v| {
                v["events"]["Stop"]
                    .as_object_mut()
                    .expect("o")
                    .remove("role");
            }),
        ),
        (
            "two owner events",
            with(&|v| v["events"]["Stop"]["role"] = json!("owner")),
        ),
        (
            "two agent events",
            with(&|v| v["events"]["UserPromptSubmit"]["role"] = json!("agent")),
        ),
        (
            "text missing",
            with(&|v| {
                v["events"]["Stop"]
                    .as_object_mut()
                    .expect("o")
                    .remove("text");
            }),
        ),
        (
            "text empty",
            with(&|v| v["events"]["Stop"]["text"] = json!([])),
        ),
        (
            "text broken pointer",
            with(&|v| v["events"]["Stop"]["text"] = json!(["last_assistant_message"])),
        ),
        (
            "unknown key in an event",
            with(&|v| v["events"]["Stop"]["matcher"] = json!("x")),
        ),
        ("unknown top-level key", with(&|v| v["extra"] = json!(true))),
        ("not an object", json!(["v", 1])),
        ("a string", json!("mapping")),
    ];
    for (what, v) in cases {
        assert!(parse(&v).is_err(), "{what}: accepted {v}");
    }
    assert!(Mapping::parse("not json").is_err(), "not JSON accepted");
    assert!(Mapping::parse("").is_err(), "empty input accepted");
}

/// R1, design §1.1: `Err` names the first broken rule, with the names the
/// design gives (`v`, `host-colon`, `unknown-key:<k>`, `pointer:<p>`).
#[test]
fn r1_error_names_the_broken_rule() {
    let mut v = r1_example();
    v["v"] = json!(2);
    let e = parse(&v).expect_err("v 2 refused");
    assert!(e.contains('v'), "{e}");

    let mut v = r1_example();
    v["host"] = json!("a:b");
    let e = parse(&v).expect_err("colon refused");
    assert!(e.contains("host-colon"), "{e}");

    let mut v = r1_example();
    v["frobnicate"] = json!(1);
    let e = parse(&v).expect_err("unknown key refused");
    assert!(e.contains("unknown-key:frobnicate"), "{e}");

    let mut v = r1_example();
    v["session"] = json!(["session_id"]);
    let e = parse(&v).expect_err("broken pointer refused");
    assert!(e.contains("pointer:"), "{e}");
}

/// R3: `adapters/claude-code.json` is exactly the R1 example, and the built-in
/// mapping of `claude-code` is that file.
#[test]
fn r3_claude_code_file_is_exactly_the_r1_example() {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("adapters")
        .join("claude-code.json");
    let s = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
    let v: Value = serde_json::from_str(&s).expect("claude-code.json is JSON");
    assert_eq!(v, r1_example(), "R3: exactly the R1 example");
    Mapping::parse(&s).expect("claude-code.json parses");
}

/// R1 ("every built-in mapping is valid"), R3: each built-in parses and the
/// Claude Code one maps as the file does; an unknown host has none.
#[test]
fn r1_r3_every_builtin_parses() {
    let m = adapter::builtin("claude-code").expect("claude-code is built in");
    assert_eq!(m.host, "claude-code");
    assert_eq!(m.event, "/hook_event_name");
    assert_eq!(m.events.len(), 2);
    assert_eq!(m.env_names(), vec!["CLAUDE_PROJECT_DIR"]);
    // D3 ships only Claude Code (decision 058 §1).
    for h in [
        "kiro",
        "antigravity",
        "cc",
        "",
        "claude-code ",
        "Claude-Code",
    ] {
        assert!(
            adapter::builtin(h).is_none(),
            "{h:?} has a built-in mapping"
        );
    }
    // The same object each time (parsed once).
    let a = adapter::builtin("claude-code").expect("a") as *const Mapping;
    let b = adapter::builtin("claude-code").expect("b") as *const Mapping;
    assert_eq!(a, b, "builtin parses once and hands out one mapping");
}

/// R18, design §1.1 "Testing feature": with `phrone-core/testing` (on for
/// these tests), `test-owner-only` has a mapping with one owner event and no
/// agent event.
#[test]
fn r18_test_owner_only_mapping_under_testing_feature() {
    let m = adapter::builtin("test-owner-only").expect("testing mapping");
    assert_eq!(m.host, "test-owner-only");
    let roles: Vec<Role> = m.events.values().map(|e| e.role).collect();
    assert_eq!(roles, vec![Role::Owner], "{:?}", m.events.keys());
}

// ---------------------------------------------------------------- R4

/// R4: no agent event → owner_only; an agent event → full; no built-in → unknown.
#[test]
fn r4_capture_mode_full_owner_only_unknown() {
    assert!(matches!(cc().capture_mode(), CaptureMode::Full));
    let mut v = r1_example();
    v["host"] = json!("owner-host");
    v["events"].as_object_mut().expect("o").remove("Stop");
    let m = parse(&v).expect("owner-only mapping parses");
    assert!(matches!(m.capture_mode(), CaptureMode::OwnerOnly));

    assert!(matches!(
        adapter::capture_mode_of("claude-code"),
        CaptureMode::Full
    ));
    assert!(matches!(
        adapter::capture_mode_of("test-owner-only"),
        CaptureMode::OwnerOnly
    ));
    for h in ["cc", "kiro", "antigravity", "", "sim-host"] {
        assert!(
            matches!(adapter::capture_mode_of(h), CaptureMode::Unknown),
            "{h:?}"
        );
    }
}

// ---------------------------------------------------------------- R2

/// A mapping whose lists have several sources, for R2.
fn layered() -> Mapping {
    parse(&json!({
        "v": 1,
        "host": "layered",
        "event": "/e",
        "session": ["/s1", "/s2", "env:SESS"],
        "project": ["/p"],
        "events": { "E": { "role": "owner", "text": ["/t1", "/nested/t2"] } }
    }))
    .expect("layered mapping parses")
}

fn session_of(g: &Got) -> String {
    match g {
        Got::Turn { session_id, .. } => session_id.clone(),
        Got::Lost { .. } => panic!("expected a turn, got {g:?}"),
    }
}

/// R2: the first source giving a non-empty string wins; a missing field,
/// null, a number, a boolean, an object, a list or "" give nothing.
#[test]
fn r2_first_non_empty_string_wins() {
    let m = layered();
    let base = json!({"e": "E", "p": "/proj", "t1": "words", "s2": "second"});
    for (what, s1) in [
        ("missing", None),
        ("null", Some(Value::Null)),
        ("number", Some(json!(12))),
        ("bool", Some(json!(true))),
        ("object", Some(json!({"x": "y"}))),
        ("list", Some(json!(["first"]))),
        ("empty string", Some(json!(""))),
    ] {
        let mut p = base.clone();
        if let Some(s1) = s1 {
            p["s1"] = s1;
        }
        let g = read_json(&m, &p, &[("SESS", "from-env")]);
        assert_eq!(session_of(&g), "second", "s1 {what}");
    }
    let mut p = base.clone();
    p["s1"] = json!("first");
    assert_eq!(session_of(&read_json(&m, &p, &[])), "first");
}

/// R2: an `env:` source is read through the given environment, in its place
/// in the list; an empty variable gives nothing.
#[test]
fn r2_env_source_in_order() {
    let m = layered();
    let p = json!({"e": "E", "p": "/proj", "t1": "words"});
    assert_eq!(
        session_of(&read_json(&m, &p, &[("SESS", "env-s")])),
        "env-s"
    );
    let g = read_json(&m, &p, &[("SESS", "")]);
    assert_eq!(reason(&g), "unmapped:no-session", "empty env gives nothing");
    let g = read_json(&m, &p, &[]);
    assert_eq!(reason(&g), "unmapped:no-session");
    // A pointer before the env source wins over it.
    let mut p2 = p.clone();
    p2["s2"] = json!("pointer-s");
    assert_eq!(
        session_of(&read_json(&m, &p2, &[("SESS", "env-s")])),
        "pointer-s"
    );
}

/// R2, R3: Claude Code's project is `CLAUDE_PROJECT_DIR` when set and not
/// empty, else `cwd`.
#[test]
fn r2_r3_claude_code_project_env_then_cwd() {
    let m = cc();
    let p = json!({
        "hook_event_name": "UserPromptSubmit", "session_id": "s", "cwd": "/from/cwd", "prompt": "hi"
    });
    let with_env = read_json(&m, &p, &[("CLAUDE_PROJECT_DIR", "/from/env")]);
    assert_eq!(
        with_env,
        Got::Turn {
            role: "owner",
            text: "hi".into(),
            session_id: "s".into(),
            project: "/from/env".into()
        }
    );
    match read_json(&m, &p, &[]) {
        Got::Turn { project, .. } => assert_eq!(project, "/from/cwd"),
        g => panic!("{g:?}"),
    }
    match read_json(&m, &p, &[("CLAUDE_PROJECT_DIR", "")]) {
        Got::Turn { project, .. } => assert_eq!(project, "/from/cwd"),
        g => panic!("{g:?}"),
    }
}

/// R2: a text value is used verbatim: whitespace, newlines, CR, tabs,
/// combining marks (not normalised), emoji, JSON escapes.
#[test]
fn r2_text_is_verbatim() {
    let m = cc();
    for text in [
        "  leading and trailing  ",
        "\n\nlines\r\nwith CRLF\n",
        "\ttabs\t",
        "e\u{301} (decomposed, not NFC)",
        "\u{e9} precomposed",
        "emoji \u{1F600} and \u{0} nul",
        "quotes \" and \\ backslash",
        " ",
    ] {
        let p = json!({"hook_event_name": "UserPromptSubmit", "session_id": "s", "cwd": "/c", "prompt": text});
        match read_json(&m, &p, &[]) {
            Got::Turn { text: t, .. } => assert_eq!(t, text, "verbatim"),
            g => panic!("{text:?}: {g:?}"),
        }
        let p = json!({"hook_event_name": "Stop", "session_id": "s", "cwd": "/c", "last_assistant_message": text});
        match read_json(&m, &p, &[]) {
            Got::Turn { text: t, role, .. } => {
                assert_eq!(t, text, "verbatim reply");
                assert_eq!(role, "agent");
            }
            g => panic!("{text:?}: {g:?}"),
        }
    }
}

/// R2 / design §1.1: pointers follow RFC 6901 (`~1` is `/`, `~0` is `~`) and
/// reach into nested objects and arrays.
#[test]
fn r2_pointers_follow_rfc6901() {
    let m = parse(&json!({
        "v": 1, "host": "ptr", "event": "/ev~1name",
        "session": ["/a~0b/0/id"], "project": ["/p"],
        "events": { "E": { "role": "owner", "text": ["/deep/x/y"] } }
    }))
    .expect("parses");
    let p = json!({"ev/name": "E", "a~b": [{"id": "sess"}], "p": "/proj", "deep": {"x": {"y": "said"}}});
    assert_eq!(
        read_json(&m, &p, &[]),
        Got::Turn {
            role: "owner",
            text: "said".into(),
            session_id: "sess".into(),
            project: "/proj".into()
        }
    );
}

// ---------------------------------------------------------------- R7, R8

/// R7: not UTF-8, or not a JSON object, is `unmapped:not-json`.
#[test]
fn r7_not_json() {
    let m = cc();
    let env = BTreeMap::new();
    for bad in [
        &b""[..],
        b"   ",
        b"not json",
        b"[1, 2]",
        b"\"a string\"",
        b"42",
        b"null",
        b"{\"hook_event_name\": \"Stop\"",
        b"\xff\xfe{}",
        b"{\"prompt\": \"\xff\"}",
    ] {
        let g = read_with(&m, bad, &env);
        assert_eq!(
            g,
            Got::Lost {
                reason: "unmapped:not-json".into(),
                session_id: None,
                project: None
            },
            "{:?}",
            String::from_utf8_lossy(bad)
        );
    }
}

/// R7: the event pointer gives no string → `unmapped:no-event`.
#[test]
fn r7_no_event() {
    let m = cc();
    for p in [
        json!({}),
        json!({"session_id": "s", "cwd": "/c", "prompt": "x"}),
        json!({"hook_event_name": null}),
        json!({"hook_event_name": 3}),
        json!({"hook_event_name": ["Stop"]}),
        json!({"hook_event_name": {"name": "Stop"}}),
    ] {
        assert_eq!(reason(&read_json(&m, &p, &[])), "unmapped:no-event", "{p}");
    }
}

/// R7: an event not in `events` → `unmapped:unknown-event`; its name (payload
/// data) is not in the reason.
#[test]
fn r7_unknown_event() {
    let m = cc();
    for ev in ["SessionStart", "StopFailure", "stop", "userpromptsubmit"] {
        let p = json!({"hook_event_name": ev, "session_id": "s", "cwd": "/c", "prompt": "x"});
        assert_eq!(
            reason(&read_json(&m, &p, &[])),
            "unmapped:unknown-event",
            "{ev}"
        );
    }
    assert_eq!(
        Unread::UnknownEvent("SessionStart".into()).reason(),
        "unmapped:unknown-event"
    );
}

/// R7, R8: every reason string of `Unread`.
#[test]
fn r7_r8_reason_strings() {
    let all = [
        (Unread::NotJson, "unmapped:not-json"),
        (Unread::NoEvent, "unmapped:no-event"),
        (Unread::UnknownEvent("X".into()), "unmapped:unknown-event"),
        (Unread::NoSession, "unmapped:no-session"),
        (Unread::NoProject, "unmapped:no-project"),
        (Unread::NoText, "unmapped:no-text"),
        (Unread::NoReply, "no-reply"),
    ];
    for (u, want) in all {
        assert_eq!(u.reason(), want);
    }
}

/// R7: session, project, text missing, each with the partial values resolved
/// so far (design §1.1: they come back for the loss mark).
#[test]
fn r7_no_session_no_project_no_text_with_partials() {
    let m = cc();
    let g = read_json(
        &m,
        &json!({"hook_event_name": "UserPromptSubmit", "cwd": "/c", "prompt": "x"}),
        &[],
    );
    assert_eq!(
        g,
        Got::Lost {
            reason: "unmapped:no-session".into(),
            session_id: None,
            project: None
        }
    );
    let g = read_json(
        &m,
        &json!({"hook_event_name": "UserPromptSubmit", "session_id": "s1", "prompt": "x"}),
        &[],
    );
    assert_eq!(
        g,
        Got::Lost {
            reason: "unmapped:no-project".into(),
            session_id: Some("s1".into()),
            project: None
        }
    );
    for prompt in [None, Some(json!("")), Some(Value::Null), Some(json!(5))] {
        let mut p = json!({"hook_event_name": "UserPromptSubmit", "session_id": "s1", "cwd": "/c"});
        if let Some(t) = prompt.clone() {
            p["prompt"] = t;
        }
        assert_eq!(
            read_json(&m, &p, &[]),
            Got::Lost {
                reason: "unmapped:no-text".into(),
                session_id: Some("s1".into()),
                project: Some("/c".into())
            },
            "prompt {prompt:?}"
        );
    }
}

/// R8: an agent event whose text has no value → `no-reply` (not `no-text`).
#[test]
fn r8_stop_without_reply_is_no_reply() {
    let m = cc();
    for reply in [None, Some(json!("")), Some(Value::Null)] {
        let mut p = json!({"hook_event_name": "Stop", "session_id": "s1", "cwd": "/c", "stop_hook_active": false});
        if let Some(r) = reply.clone() {
            p["last_assistant_message"] = r;
        }
        assert_eq!(
            read_json(&m, &p, &[("CLAUDE_PROJECT_DIR", "/proj")]),
            Got::Lost {
                reason: "no-reply".into(),
                session_id: Some("s1".into()),
                project: Some("/proj".into())
            },
            "reply {reply:?}"
        );
    }
}

/// Design §1.1: the checks run in order UTF-8/JSON → event → known event →
/// session → project → text; the first failing one names the reason.
#[test]
fn r7_checks_run_in_the_design_order() {
    let m = cc();
    // Nothing usable at all: the event comes before session/project/text.
    assert_eq!(
        reason(&read_json(&m, &json!({"x": 1}), &[])),
        "unmapped:no-event"
    );
    // Unknown event before missing session.
    assert_eq!(
        reason(&read_json(&m, &json!({"hook_event_name": "Nope"}), &[])),
        "unmapped:unknown-event"
    );
    // Session before project and text.
    assert_eq!(
        reason(&read_json(&m, &json!({"hook_event_name": "Stop"}), &[])),
        "unmapped:no-session"
    );
    // Project before text / reply.
    assert_eq!(
        reason(&read_json(
            &m,
            &json!({"hook_event_name": "Stop", "session_id": "s"}),
            &[]
        )),
        "unmapped:no-project"
    );
    assert_eq!(
        reason(&read_json(
            &m,
            &json!({"hook_event_name": "UserPromptSubmit", "session_id": "s"}),
            &[]
        )),
        "unmapped:no-project"
    );
}

/// R5 (via the mapping): a full payload maps to role, text, session, project.
#[test]
fn r5_prompt_and_reply_map_to_turns() {
    let m = cc();
    let env = [("CLAUDE_PROJECT_DIR", "/Users/o/proj")];
    let p = json!({
        "session_id": "abc123", "transcript_path": "/t.jsonl", "cwd": "/Users/o/proj/sub",
        "permission_mode": "default", "hook_event_name": "UserPromptSubmit",
        "prompt": "Write a function"
    });
    assert_eq!(
        read_json(&m, &p, &env),
        Got::Turn {
            role: "owner",
            text: "Write a function".into(),
            session_id: "abc123".into(),
            project: "/Users/o/proj".into()
        }
    );
    let p = json!({
        "session_id": "abc123", "transcript_path": "/t.jsonl", "cwd": "/Users/o/proj",
        "permission_mode": "default", "hook_event_name": "Stop", "stop_hook_active": false,
        "last_assistant_message": "Done."
    });
    assert_eq!(
        read_json(&m, &p, &env),
        Got::Turn {
            role: "agent",
            text: "Done.".into(),
            session_id: "abc123".into(),
            project: "/Users/o/proj".into()
        }
    );
}

// ---------------------------------------------------------------- R9

/// Keys the Claude Code mapping names; extra fields never use them.
const NAMED: [&str; 5] = [
    "hook_event_name",
    "session_id",
    "cwd",
    "prompt",
    "last_assistant_message",
];

fn any_json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(|n| json!(n)),
        any::<f64>()
            .prop_filter("finite", |f| f.is_finite())
            .prop_map(|f| json!(f)),
        ".{0,40}".prop_map(Value::String),
    ];
    leaf.prop_recursive(6, 64, 8, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
            // Keys may repeat the named ones *inside* nested values: only
            // the top-level named fields are read.
            prop::collection::btree_map(".{0,12}", inner, 0..6)
                .prop_map(|m| Value::Object(m.into_iter().collect())),
        ]
    })
}

fn extra_fields() -> impl Strategy<Value = Vec<(String, Value)>> {
    prop::collection::vec(
        (
            "[a-zA-Z_~/ .\u{e9}]{0,16}"
                .prop_filter("not a named key", |k| !NAMED.contains(&k.as_str())),
            any_json(),
        ),
        0..12,
    )
}

/// Base payloads: one per outcome class, so R9 holds for losses too.
fn base_payloads() -> Vec<Value> {
    vec![
        json!({"hook_event_name": "UserPromptSubmit", "session_id": "s", "cwd": "/c", "prompt": "  hi\n"}),
        json!({"hook_event_name": "Stop", "session_id": "s", "cwd": "/c", "last_assistant_message": "ok"}),
        json!({"hook_event_name": "Stop", "session_id": "s", "cwd": "/c"}),
        json!({"hook_event_name": "UserPromptSubmit", "session_id": "s", "cwd": "/c"}),
        json!({"hook_event_name": "UserPromptSubmit", "session_id": "s"}),
        json!({"hook_event_name": "UserPromptSubmit"}),
        json!({"hook_event_name": "SessionStart", "session_id": "s"}),
        json!({"session_id": "s"}),
    ]
}

proptest! {
    #![proptest_config(common::proptest_config(256))]

    /// R9: extra fields at the top level, of any nesting and size, never
    /// change the result (turn or loss reason and partials).
    #[test]
    fn r9_unknown_fields_never_change_the_result(
        which in 0usize..8,
        extra in extra_fields(),
        with_env in any::<bool>(),
    ) {
        let m = cc();
        let base = base_payloads()[which].clone();
        let env: Vec<(&str, &str)> = if with_env {
            vec![("CLAUDE_PROJECT_DIR", "/env/proj")]
        } else {
            vec![]
        };
        let want = read_json(&m, &base, &env);
        let mut p = base.clone();
        for (k, v) in extra {
            p[k.as_str()] = v;
        }
        prop_assert_eq!(read_json(&m, &p, &env), want);
    }

    /// R9: extra unrelated environment variables never change the result.
    #[test]
    fn r9_unrelated_env_never_changes_the_result(
        which in 0usize..8,
        vars in prop::collection::btree_map("[A-Z_]{1,12}", ".{0,20}", 0..8),
    ) {
        let m = cc();
        let base = base_payloads()[which].clone();
        let want = read_json(&m, &base, &[]);
        let env: BTreeMap<String, String> = vars
            .into_iter()
            .filter(|(k, _)| k != "CLAUDE_PROJECT_DIR")
            .collect();
        prop_assert_eq!(read_with(&m, base.to_string().as_bytes(), &env), want);
    }
}

/// R9: a big payload (close to D2's 1 MiB limit) with deep nesting maps as
/// the same payload without the extras.
#[test]
fn r9_large_and_deep_extras_are_ignored() {
    let m = cc();
    let base = json!({"hook_event_name": "UserPromptSubmit", "session_id": "s", "cwd": "/c", "prompt": "p"});
    let want = read_json(&m, &base, &[]);
    let mut p = base.clone();
    p["big"] = json!("x".repeat(900 * 1024));
    let mut deep = json!("leaf");
    for _ in 0..100 {
        deep = json!({"d": deep, "prompt": "not this one"});
    }
    p["deep"] = deep;
    assert_eq!(read_json(&m, &p, &[]), want);
}

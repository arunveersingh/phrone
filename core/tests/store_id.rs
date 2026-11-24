//! specs/D1 R18 (store id; decisions 051 §5, 052 Q7): `Store::store_id()`
//! is created once with the store, stable across reopen, distinct between
//! stores, and given to an older file at its first open; `schema_version`
//! stays 1. Design §4: `st_` + UUIDv7 in `meta.store_id`.

mod common;

use common::*;
use phrone_core::store::{SCHEMA_VERSION, Store};

fn meta(path: &std::path::Path, key: &str) -> Option<String> {
    use rusqlite::OptionalExtension;
    raw(path)
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()
        .expect("meta query")
}

fn assert_id_form(id: &str) {
    let rest = id
        .strip_prefix("st_")
        .unwrap_or_else(|| panic!("store id {id:?} does not start with st_"));
    let u = uuid::Uuid::parse_str(rest).unwrap_or_else(|e| panic!("{id:?}: not a UUID: {e}"));
    assert_eq!(u.get_version_num(), 7, "{id:?} is not a UUIDv7");
}

#[test]
fn stable_across_reopen() {
    let (_d, path) = temp_db();
    let first = {
        let s = det_store(&path);
        s.store_id().expect("store_id")
    };
    assert_id_form(&first);
    // Kept in meta, written with the schema (before any event).
    assert_eq!(meta(&path, "store_id").as_deref(), Some(first.as_str()));
    // Reopen, append, reopen again: same id every time.
    {
        let mut s = det_store(&path);
        assert_eq!(s.store_id().expect("store_id"), first);
        s.append(event(1)).expect("append");
        assert_eq!(s.store_id().expect("store_id"), first);
    }
    let s = Store::open(&path).expect("reopen");
    assert_eq!(s.store_id().expect("store_id"), first);
    // Keyed open sees the same id.
    drop(s);
    let k = keyed_store(&path, "k");
    assert_eq!(k.store_id().expect("store_id"), first);
}

#[test]
fn distinct_for_new_stores() {
    let mut ids = std::collections::BTreeSet::new();
    let mut dirs = Vec::new();
    for _ in 0..20 {
        let (d, path) = temp_db();
        // Same deterministic clock and event ids: the store id must not
        // come from them.
        let s = det_store(&path);
        let id = s.store_id().expect("store_id");
        assert_id_form(&id);
        assert!(ids.insert(id.clone()), "two stores share id {id}");
        dirs.push(d);
    }
}

/// A file as C1/C2 created it before D1: the C1 schema and
/// `schema_version = 1`, no `store_id`.
fn older_file(path: &std::path::Path, events: u64) {
    // Write events with today's code, then remove the id, so the file is
    // byte-for-byte what a pre-D1 store would hold in `meta`.
    store_with(path, events);
    let c = raw(path);
    c.execute("DELETE FROM meta WHERE key = 'store_id'", [])
        .expect("delete store_id");
    let keys: Vec<String> = {
        let mut st = c
            .prepare("SELECT key FROM meta ORDER BY key")
            .expect("prepare");
        st.query_map([], |r| r.get(0))
            .expect("query")
            .map(|r| r.expect("row"))
            .collect()
    };
    assert_eq!(keys, vec!["schema_version".to_string()], "pre-D1 meta");
}

#[test]
fn older_file_gets_id_schema_stays_1() {
    let (_d, path) = temp_db();
    older_file(&path, 3);
    let id = {
        let s = Store::open(&path).expect("open older file");
        let id = s.store_id().expect("store_id of older file");
        assert_id_form(&id);
        // The chain is untouched by getting an id.
        assert_eq!(s.verify().expect("verify").count, 3);
        id
    };
    assert_eq!(meta(&path, "store_id").as_deref(), Some(id.as_str()));
    assert_eq!(
        meta(&path, "schema_version").as_deref(),
        Some(SCHEMA_VERSION.to_string().as_str())
    );
    assert_eq!(SCHEMA_VERSION, 1, "D1 does not change schema_version");
    // The id given at the first open is kept from then on.
    let s = Store::open(&path).expect("reopen");
    assert_eq!(s.store_id().expect("store_id"), id);
}

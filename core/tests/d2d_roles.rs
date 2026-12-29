//! specs/D2d R1, R3, R5 (pure part), R11 (pure part), and the v2 request
//! line of R2/R4: `phrone_core::anchor`, pure functions over the log text.
//!
//! Written by the test author from the spec only (tests first, tier 1).
//!
//! Test seams the implementer must provide (names from the design's module
//! table where it gives them; the rest chosen here as the smallest seam):
//!
//! ```ignore
//! // phrone_core::anchor
//! pub struct Entry { pub time: u64, pub role: Option<String>, pub store: String,
//!                    pub seq: u64, pub head: [u8; 32] }       // role: None for v1
//! pub fn is_role(s: &str) -> bool;                  // global | turns | p-<16 lowercase hex>
//! pub fn role_of_project(path: &str) -> String;     // ASSUMED: takes the path as a &str,
//!                                                   // exactly as projects.toml holds it
//! pub fn request_line(role: &str, store: &str, seq: u64, head: &[u8; 32]) -> String;
//! pub struct Report { .., pub newest_by_role: BTreeMap<String, (String, u64)>,
//!                         // role -> (store, time) of the LAST entry in log order
//!                     pub not_open: BTreeMap<String, (Option<String>, u64)>, .. }
//!                         // store -> (role of its newest v2 entry, that entry's time)
//! pub struct Replaced { pub role: String, pub anchored_store: String,
//!                       pub open_store: String, pub anchored_at: u64 }  // ASSUMED fields (R8 JSON names)
//! pub fn replaced(newest_by_role: &BTreeMap<String, (String, u64)>,
//!                 open: &[(&str, &str)]) -> Vec<Replaced>;            // ASSUMED: open = (role, store)
//! ```
//!
//! Further assumptions:
//! - `check` fills `newest_by_role` from every entry that has a role,
//!   whether or not its store is open (the swapped-out store is never
//!   open), and `not_open` from every entry whose store is not open.
//! - `Report::merge(later)` keeps the later slice's entry for a role that
//!   both slices have (design: "merge keeps the later slice's").
//! - The order of `replaced(..)`'s result is not asserted (sorted here).
//! - R11's `last_at` is asserted only for a store whose lines are all v2 or
//!   all v1 (for v1-only: the newest line's time). A store with v2 then
//!   later v1 lines is left open by the spec ("that entry's time").

mod common;

use std::collections::BTreeMap;

use common::{event, hex, sha256, temp_db};
use phrone_core::anchor::{
    Replaced, Report, check, is_role, parse_log, replaced, request_line, role_of_project,
};
use phrone_core::store::Store;

const SA: &str = "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab";
const SB: &str = "st_0193f2a5-0000-7000-8000-000000000001";
const SC: &str = "st_0193f2a6-1111-7111-8111-111111111111";
const PROLE: &str = "p-0123456789abcdef";

fn v1(time: u64, store: &str, seq: u64) -> String {
    format!("{time} {store} {seq} {}\n", hex(&sha256(b"h")))
}

fn v2(time: u64, role: &str, store: &str, seq: u64) -> String {
    format!("{time} {role} {store} {seq} {}\n", hex(&sha256(b"h")))
}

/// The report over `text` with no store open.
fn report_of(text: &str) -> Report {
    let (entries, bad) = parse_log(text);
    assert_eq!(bad, 0, "test log is well-formed: {text}");
    check(&entries, &[])
}

fn sorted(mut v: Vec<Replaced>) -> Vec<Replaced> {
    v.sort_by(|a, b| a.role.cmp(&b.role));
    v
}

// ---------------------------------------------------------------- R1

/// specs/D2d R1: the project role is `p-` + the first 8 bytes, lowercase
/// hex, of SHA-256 over the path string.
#[test]
fn d2d_r1_role_of_project_is_p_and_8_bytes_of_sha256() {
    for path in [
        "/Users/owner/code/app/.phrone/phrone.db",
        "/tmp/x/.phrone/phrone.db",
        "/a b/ünïcode/.phrone/phrone.db",
    ] {
        let want = format!("p-{}", hex(&sha256(path.as_bytes())[..8]));
        assert_eq!(role_of_project(path), want, "{path}");
    }
}

/// specs/D2d R1: a known vector (computed outside the code with `shasum -a
/// 256`).
#[test]
fn d2d_r1_role_of_project_known_vector() {
    assert_eq!(
        role_of_project("/Users/owner/code/app/.phrone/phrone.db"),
        "p-f1da0fee4dc49d65"
    );
}

/// specs/D2d R1: the path is hashed exactly as given: no normalising of a
/// trailing slash, `..` or case.
#[test]
fn d2d_r1_role_of_project_hashes_the_path_exactly() {
    let a = role_of_project("/x/p/.phrone/phrone.db");
    for other in [
        "/x/p/.phrone/phrone.db/",
        "/x/q/../p/.phrone/phrone.db",
        "/X/p/.phrone/phrone.db",
        "x/p/.phrone/phrone.db",
    ] {
        assert_ne!(a, role_of_project(other), "{other}");
    }
    assert_eq!(
        a,
        role_of_project("/x/p/.phrone/phrone.db"),
        "deterministic"
    );
    assert_eq!(a.len(), 18);
    assert!(is_role(&a), "{a}");
}

/// specs/D2d R1, R2: the role grammar.
#[test]
fn d2d_r1_is_role_grammar() {
    for ok in [
        "global",
        "turns",
        PROLE,
        "p-0000000000000000",
        "p-ffffffffffffffff",
    ] {
        assert!(is_role(ok), "{ok} is a role");
    }
    for bad in [
        "",
        "Global",
        "GLOBAL",
        "turn",
        "project",
        "p-",
        "p-0123456789abcde",   // 15 hex
        "p-0123456789abcdef0", // 17 hex
        "p-0123456789ABCDEF",
        "p-0123456789abcdeg",
        "P-0123456789abcdef",
        "p_0123456789abcdef",
        " global",
        "global ",
    ] {
        assert!(!is_role(bad), "{bad:?} is not a role");
    }
}

// ---------------------------------------------------------------- R2/R4

/// specs/D2d R2, R4: the daemon's request line is
/// `anchor v2 <role> <store> <seq> <head-hex>\n`.
#[test]
fn d2d_r4_request_line_is_v2_with_the_role() {
    let h = sha256(b"head");
    assert_eq!(
        request_line("turns", SA, 42, &h),
        format!("anchor v2 turns {SA} 42 {}\n", hex(&h))
    );
    assert_eq!(
        request_line(PROLE, SB, u64::MAX, &h),
        format!("anchor v2 {PROLE} {SB} {} {}\n", u64::MAX, hex(&h))
    );
    let longest = request_line("p-ffffffffffffffff", SA, u64::MAX, &[0xab; 32]);
    assert!(longest.len() <= 160, "D2a R2 limit: {}", longest.len());
}

// ---------------------------------------------------------------- R3

/// specs/D2d R3: 4-field lines (v1) parse with no role; 5-field lines (v2)
/// parse with their role.
#[test]
fn d2d_r3_parse_log_reads_v1_and_v2_lines() {
    let text = [
        v1(10, SA, 1),
        v2(20, "global", SB, 2),
        v2(30, "turns", SC, 3),
        v2(40, PROLE, SA, 4),
    ]
    .concat();
    let (e, bad) = parse_log(&text);
    assert_eq!(bad, 0);
    assert_eq!(e.len(), 4);
    assert_eq!(e[0].role, None);
    assert_eq!((e[0].time, e[0].store.as_str(), e[0].seq), (10, SA, 1));
    assert_eq!(e[1].role.as_deref(), Some("global"));
    assert_eq!((e[1].time, e[1].store.as_str(), e[1].seq), (20, SB, 2));
    assert_eq!(e[1].head, sha256(b"h"));
    assert_eq!(e[2].role.as_deref(), Some("turns"));
    assert_eq!(e[3].role.as_deref(), Some(PROLE));
    assert_eq!(e[3].store, SA);
}

/// specs/D2d R3: a 5-field line with a bad role is malformed (counted in
/// `bad_lines`); the good lines around it are kept.
#[test]
fn d2d_r3_bad_role_is_a_bad_line() {
    let hx = hex(&sha256(b"h"));
    let bad = [
        format!("10 GLOBAL {SA} 1 {hx}\n"),
        format!("10 Turns {SA} 1 {hx}\n"),
        format!("10 project {SA} 1 {hx}\n"),
        format!("10 p-0123456789abcde {SA} 1 {hx}\n"),
        format!("10 p-0123456789abcdef0 {SA} 1 {hx}\n"),
        format!("10 p-0123456789ABCDEF {SA} 1 {hx}\n"),
        format!("10  {SA} 1 {hx}\n"), // empty role field
        format!("10 global {SA} 1 {hx} extra\n"),
        format!("10 global global {SA} 1 {hx}\n"),
        format!("10 {SA} global 1 {hx}\n"), // role in the store's place
        format!("10 global {SA} 0 {hx}\n"), // v2 rules for seq still hold
        format!("10 global st_nope 1 {hx}\n"),
    ];
    let mut text = v2(1, "global", SA, 1);
    for b in &bad {
        text.push_str(b);
    }
    text.push_str(&v1(2, SB, 1));
    let (e, n) = parse_log(&text);
    assert_eq!(n, bad.len() as u64, "every malformed line counts");
    assert_eq!(e.len(), 2);
    assert_eq!(e[0].role.as_deref(), Some("global"));
    assert_eq!(e[1].role, None);
}

// ---------------------------------------------------------------- R5

/// specs/D2d R5: the newest (last in log order) entry per role decides,
/// whatever the times say.
#[test]
fn d2d_r5_newest_by_role_is_the_last_entry_in_log_order() {
    let text = [
        v2(100, "global", SA, 1),
        v2(200, "turns", SB, 1),
        v2(300, "global", SC, 2),
        v2(50, "turns", SA, 7), // older time, later line
    ]
    .concat();
    let r = report_of(&text);
    let want: BTreeMap<String, (String, u64)> = [
        ("global".to_string(), (SC.to_string(), 300)),
        ("turns".to_string(), (SA.to_string(), 50)),
    ]
    .into_iter()
    .collect();
    assert_eq!(r.newest_by_role, want);
}

/// specs/D2d R5: v1 entries never enter the per-role map.
#[test]
fn d2d_r5_v1_entries_have_no_role() {
    let text = [v2(1, "global", SA, 1), v1(2, SB, 1), v1(3, SC, 1)].concat();
    let r = report_of(&text);
    assert_eq!(r.newest_by_role.len(), 1);
    assert_eq!(r.newest_by_role["global"], (SA.to_string(), 1));
}

/// specs/D2d R5: a role whose newest entry names another store than the
/// open one is replaced; the result says which ids and when.
#[test]
fn d2d_r5_replaced_when_newest_names_another_store() {
    let r = report_of(&[v2(100, "global", SA, 1), v2(200, "turns", SB, 1)].concat());
    let got = sorted(replaced(
        &r.newest_by_role,
        &[("global", SC), ("turns", SB)],
    ));
    assert_eq!(got.len(), 1, "{got:?}");
    let x = &got[0];
    assert_eq!(x.role, "global");
    assert_eq!(x.anchored_store, SA);
    assert_eq!(x.open_store, SC);
    assert_eq!(x.anchored_at, 100);
}

/// specs/D2d R5: an older entry for the open store does not save a role
/// whose newest entry names another store; a newer one does.
#[test]
fn d2d_r5_only_the_newest_entry_counts() {
    let r = report_of(&[v2(1, "turns", SC, 1), v2(2, "turns", SA, 1)].concat());
    let got = replaced(&r.newest_by_role, &[("turns", SC)]);
    assert_eq!(got.len(), 1, "newest names SA: {got:?}");
    assert_eq!(got[0].anchored_store, SA);
    assert_eq!(got[0].anchored_at, 2);

    let r = report_of(&[v2(1, "turns", SA, 1), v2(2, "turns", SC, 1)].concat());
    assert!(
        replaced(&r.newest_by_role, &[("turns", SC)]).is_empty(),
        "newest names the open store"
    );
}

/// specs/D2d R5: v1 entries naming another store never make a role
/// replaced, even when they come after the role's v2 entry.
#[test]
fn d2d_r5_v1_entries_never_replace() {
    let r = report_of(&[v2(1, "global", SC, 1), v1(2, SA, 1), v1(3, SB, 9)].concat());
    assert!(replaced(&r.newest_by_role, &[("global", SC)]).is_empty());
    let r = report_of(&[v1(2, SA, 1), v1(3, SB, 9)].concat());
    assert!(replaced(&r.newest_by_role, &[("global", SC), ("turns", SA)]).is_empty());
}

/// specs/D2d R5: a role with no entry is not replaced; a role in the log
/// with no open store is not replaced either.
#[test]
fn d2d_r5_role_without_entry_is_not_replaced() {
    let r = report_of(&v2(1, PROLE, SA, 1));
    assert!(replaced(&r.newest_by_role, &[("global", SB), ("turns", SC)]).is_empty());
    assert!(replaced(&BTreeMap::new(), &[("global", SB)]).is_empty());
    assert!(
        replaced(&r.newest_by_role, &[]).is_empty(),
        "no open store has the role"
    );
}

/// specs/D2d R5: every replaced role is reported, project roles included.
#[test]
fn d2d_r5_several_roles_replaced() {
    let r = report_of(
        &[
            v2(1, "global", SA, 1),
            v2(2, "turns", SA, 1),
            v2(3, PROLE, SB, 1),
        ]
        .concat(),
    );
    let got = sorted(replaced(
        &r.newest_by_role,
        &[("global", SC), ("turns", SA), (PROLE, SC)],
    ));
    let roles: Vec<&str> = got.iter().map(|x| x.role.as_str()).collect();
    assert_eq!(roles, vec!["global", PROLE]);
    assert_eq!(got[1].anchored_store, SB);
    assert_eq!(got[1].open_store, SC);
    assert_eq!(got[1].anchored_at, 3);
}

/// specs/D2d R5, design ("merge keeps the later slice's"): merging two
/// slice reports keeps the later slice's newest entry per role, and keeps
/// roles only the earlier slice has.
#[test]
fn d2d_r5_merge_keeps_the_later_slices_newest_by_role() {
    let mut first = report_of(&[v2(500, "global", SA, 1), v2(600, "turns", SA, 2)].concat());
    let later = report_of(&[v2(100, "global", SB, 3), v2(110, PROLE, SC, 1)].concat());
    first.merge(later);
    let want: BTreeMap<String, (String, u64)> = [
        ("global".to_string(), (SB.to_string(), 100)),
        ("turns".to_string(), (SA.to_string(), 600)),
        (PROLE.to_string(), (SC.to_string(), 110)),
    ]
    .into_iter()
    .collect();
    assert_eq!(first.newest_by_role, want);
}

/// specs/D2d R5: the per-role map is the same whether the log is checked
/// in one piece or in slices that are merged (R15 of D2a).
#[test]
fn d2d_r5_sliced_check_equals_whole_check() {
    let lines: Vec<String> = (1..=40u64)
        .map(|i| {
            let role = ["global", "turns", PROLE][(i % 3) as usize];
            let store = [SA, SB, SC][((i * 7) % 3) as usize];
            if i % 5 == 0 {
                v1(i, store, i)
            } else {
                v2(i, role, store, i)
            }
        })
        .collect();
    let whole = report_of(&lines.concat());
    for size in [1usize, 3, 7, 40] {
        let mut merged = Report::default();
        for chunk in lines.chunks(size) {
            merged.merge(report_of(&chunk.concat()));
        }
        assert_eq!(
            merged.newest_by_role, whole.newest_by_role,
            "slices of {size}"
        );
    }
}

// ---------------------------------------------------------------- R11

/// specs/D2d R11 (pure part): every store in the log that is not open is
/// listed with the role of its newest v2 entry (null for v1 only) and that
/// entry's time; open stores are not listed.
#[test]
fn d2d_r11_not_open_lists_stores_that_are_not_open() {
    let (_d, p) = temp_db();
    let mut s = common::det_store(&p);
    s.append(event(1)).expect("append");
    let open = s.store_id().expect("id");
    let h1 = s.hash_at(1).expect("hash").expect("event");
    let text = [
        v2(10, "global", SA, 1),
        v2(20, "turns", SA, 2), // newest v2 of SA: role turns, time 20
        v1(30, SB, 1),
        v1(40, SB, 2), // v1 only: role null, newest time 40
        v2(50, PROLE, SC, 1),
        format!("60 turns {open} 1 {}\n", hex(&h1)), // open: not listed
    ]
    .concat();
    let (entries, bad) = parse_log(&text);
    assert_eq!(bad, 0);
    let r = check(&entries, &[(open.as_str(), &s)]);
    let want: BTreeMap<String, (Option<String>, u64)> = [
        (SA.to_string(), (Some("turns".to_string()), 20)),
        (SB.to_string(), (None, 40)),
        (SC.to_string(), (Some(PROLE.to_string()), 50)),
    ]
    .into_iter()
    .collect();
    assert_eq!(r.not_open, want);
    assert_eq!(r.good, 1, "the open store's entry is still checked");
    assert_eq!(r.other_stores, 5, "D2a R14 count unchanged");
}

/// specs/D2d R11: an open store's role still enters the per-role map (it is
/// the entry R5 compares).
#[test]
fn d2d_r11_open_store_entries_count_for_their_role() {
    let (_d, p) = temp_db();
    let mut s = common::det_store(&p);
    s.append(event(1)).expect("append");
    let open = s.store_id().expect("id");
    let h1 = s.hash_at(1).expect("hash").expect("event");
    let text = [
        v2(10, "turns", SA, 1),
        format!("20 turns {open} 1 {}\n", hex(&h1)),
    ]
    .concat();
    let (entries, _) = parse_log(&text);
    let r = check(&entries, &[(open.as_str(), &s)]);
    assert_eq!(r.newest_by_role["turns"], (open.clone(), 20));
    assert!(replaced(&r.newest_by_role, &[("turns", open.as_str())]).is_empty());
    let _: &Store = &s;
}

/// specs/D2d R11: merged slices keep each not-open store's newest v2 role
/// and time.
#[test]
fn d2d_r11_merge_keeps_the_later_not_open_entry() {
    let mut first = report_of(&[v2(10, "global", SA, 1), v1(15, SB, 1)].concat());
    let later = report_of(&[v2(20, "turns", SA, 2), v2(25, PROLE, SC, 1)].concat());
    first.merge(later);
    assert_eq!(first.not_open[SA], (Some("turns".to_string()), 20));
    assert_eq!(first.not_open[SB], (None, 15));
    assert_eq!(first.not_open[SC], (Some(PROLE.to_string()), 25));
    assert_eq!(first.not_open.len(), 3);
}

/// Review H2 (2026-12-29): the daemon's project role is taken from the
/// path with repeated `/`, `.` components and a trailing `/` removed, so
/// rewriting the same path in another form in projects.toml does not give
/// the project a fresh role without history. `role_of_project` itself
/// still hashes exactly what it is given.
#[test]
fn d2d_h2_project_role_ignores_another_spelling_of_the_same_path() {
    use phrone_core::anchor::project_role;
    use std::path::Path;
    let want = role_of_project("/x/p/.phrone/phrone.db");
    for same in [
        "/x/p/.phrone/phrone.db",
        "/x//p/.phrone/phrone.db",
        "/x/./p/.phrone/phrone.db",
        "//x/p//.phrone///phrone.db",
        "/x/p/.phrone/phrone.db/",
    ] {
        assert_eq!(project_role(Path::new(same)), want, "{same}");
    }
    // `..` is not resolved (it may cross a symlink): another path.
    assert_ne!(project_role(Path::new("/x/q/../p/.phrone/phrone.db")), want);
    assert_ne!(project_role(Path::new("/x/q/.phrone/phrone.db")), want);
}

/// Mutation gap (D2d run): `..` is kept with exactly one `/` before it,
/// also straight after the root.
#[test]
fn d2d_h2_project_role_keeps_parent_components_exactly() {
    use phrone_core::anchor::project_role;
    use std::path::Path;
    for p in ["/x/q/../p/.phrone/phrone.db", "/../x/.phrone/phrone.db"] {
        assert_eq!(project_role(Path::new(p)), role_of_project(p), "{p}");
    }
}

/// Mutation gap (D2d run): log times print as RFC 3339 UTC (value checked
/// outside the code with Python's datetime).
#[test]
fn d2d_r8_time_rfc3339_known_values() {
    use phrone_core::anchor::time_rfc3339;
    assert_eq!(time_rfc3339(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(time_rfc3339(1_766_000_000), "2025-12-17T19:33:20.000Z");
}

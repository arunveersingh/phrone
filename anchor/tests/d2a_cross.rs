//! specs/D2a R1, design §1.3: the request line the daemon builds
//! (`phrone_core::anchor::request_line`) is exactly the form the helper
//! accepts (`anchor::request::parse`). phrone-core is a dev-dependency of
//! this crate only; the helper itself never links it (R4).
//!
//! Written by the test author from the spec only (tests first).

use anchor::request::parse;
use phrone_core::anchor::request_line;

#[test]
fn d2a_r1_request_line_parses_in_the_helper() {
    let store = "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab";
    let heads: [[u8; 32]; 3] = [[0u8; 32], [0xff; 32], {
        let mut h = [0u8; 32];
        for (i, b) in h.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(37).wrapping_add(11);
        }
        h
    }];
    for head in heads {
        for seq in [1u64, 2, 499, 500, 501, 1_000_000, u64::MAX] {
            // specs/D2d R2, R4: core writes v2 with a role.
            let line = request_line("turns", store, seq, &head);
            let r = parse(line.as_bytes())
                .unwrap_or_else(|_| panic!("helper refused core's line {line:?}"));
            assert_eq!(r.role.as_deref(), Some("turns"), "{line:?}");
            assert_eq!(r.store, store, "{line:?}");
            assert_eq!(r.seq, seq, "{line:?}");
            assert_eq!(r.head, head, "{line:?}");
        }
    }
}

#[test]
fn d2a_r1_request_line_is_one_line_within_160_bytes() {
    let store = "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab";
    // specs/D2d: the longest role.
    let line = request_line("p-ffffffffffffffff", store, u64::MAX, &[0xab; 32]);
    assert!(line.ends_with('\n'), "{line:?}");
    assert_eq!(line.matches('\n').count(), 1, "{line:?}");
    assert!(line.len() <= 160, "R2 limit: {} bytes", line.len());
}

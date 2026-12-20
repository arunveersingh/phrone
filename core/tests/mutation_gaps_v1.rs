//! specs/V1: `utc_millis` (made public for R3's `from`, C3) had no test in
//! core, so a core mutant of it survived core's own suite
//! (specs/V1/mutation.md). Written from C3: `YYYY-MM-DDTHH:MM:SS[.f…]Z`,
//! UTC `Z` only, compared as an instant.

use phrone_core::extract::utc_millis;

#[test]
fn v1_mut_utc_millis_reads_the_store_form() {
    assert_eq!(utc_millis("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(utc_millis("1970-01-01T00:00:00.001Z"), Some(1));
    assert_eq!(
        utc_millis("2026-12-10T14:02:00.000Z"),
        Some(1_796_911_320_000)
    );
    assert_eq!(
        utc_millis("2000-02-29T12:34:56.789Z"),
        Some(951_827_696_789)
    );
}

#[test]
fn v1_mut_utc_millis_refuses_other_forms() {
    for s in [
        "",
        "2026-12-10",
        "2026-12-10T14:02:00",
        "2026-12-10T14:02:00+01:00",
        "7d",
    ] {
        assert_eq!(utc_millis(s), None, "{s:?}");
    }
}

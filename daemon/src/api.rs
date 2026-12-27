//! The route table (specs/D1 R6, design §5; decisions 051 §1, 052 Q6).
//!
//! Every api-v0 §4 route is placed in exactly one of `SHIPS`, `OWNER_ONLY`
//! and `NOT_IN_SUBSET`, written as `(method, path)` exactly as api-v0 §4
//! writes it (placeholders such as `{id}` kept; `*` for a row that names no
//! method). `OWNER_ONLY_PREFIXES` covers "any route under". Anything that is
//! in no list is `not-in-subset`: only the `SHIPS` routes are served.
//! `POST /v0/extract` joined them in specs/E1a (decision 061 §1).

/// `(method, path template)`.
pub type Route = (&'static str, &'static str);

/// Served (R6).
pub const SHIPS: &[Route] = &[
    ("GET", "/v0/health"),
    ("POST", "/v0/turns"),
    ("POST", "/v0/extract"),
    // specs/V1 R1, decision 067: read-only.
    ("GET", "/v0/decisions"),
    // specs/D2a, decision 074 §2: read-only.
    ("GET", "/v0/anchor"),
];

/// Refused with `owner-only` from any caller (R6, 051 §1, design §5).
pub const OWNER_ONLY: &[Route] = &[
    // decisions.* writes except open, resolve, resolve_by_correlation, outcome
    ("PATCH", "/v0/decisions/{id}"),
    ("POST", "/v0/decisions/{id}/exclude"),
    ("POST", "/v0/decisions/{id}/include"),
    ("POST", "/v0/decisions/{id}/retract"),
    ("POST", "/v0/decisions/{id}/forget"),
    ("GET", "/v0/decisions/{id}/forget/preview"),
    ("POST", "/v0/decisions:backfill"),
    // principles.* writes
    ("POST", "/v0/principles"),
    ("PATCH", "/v0/principles/{id}"),
    ("POST", "/v0/principles:merge"),
    ("POST", "/v0/principles/{id}:split"),
    ("DELETE", "/v0/principles/{id}"),
    ("POST", "/v0/principles/{id}/flags"),
    // questions.answer, autonomy.set
    ("POST", "/v0/questions/{id}/answer"),
    ("PUT", "/v0/autonomy/{category}"),
    // candidates confirm / edit / reject, compile apply (owner_ui only)
    ("POST", "/v0/candidates:confirm"),
    ("POST", "/v0/candidates:edit"),
    ("POST", "/v0/candidates:reject"),
    ("POST", "/v0/compile:apply"),
    // training policy set, delete_all (owner_ui only)
    ("PUT", "/v0/training/policy"),
    ("POST", "/v0/principals/{id}:delete"),
    // tokens.* (owner_ui only); every route under it via the prefix too
    ("*", "/v0/tokens"),
    // events.emit (importer role, issued from the UI)
    ("POST", "/v0/events"),
];

/// Every route under these prefixes is owner-only (`/v0/settings`,
/// `/v0/registry`, and `/v0/tokens` for `tokens.*`).
pub const OWNER_ONLY_PREFIXES: &[&str] = &["/v0/settings", "/v0/registry", "/v0/tokens"];

/// api-v0 routes deliberately left out of D1: `not-in-subset` (requirements
/// §5 names the item that needs each).
pub const NOT_IN_SUBSET: &[Route] = &[
    // §4.1
    ("GET", "/v0/events/{id}"),
    ("GET", "/v0/events"),
    ("GET", "/v0/events/stream"),
    // §4.2
    ("POST", "/v0/decisions"),
    ("POST", "/v0/decisions/{id}/resolve"),
    ("POST", "/v0/decisions:resolve"),
    ("POST", "/v0/decisions/{id}/outcome"),
    ("GET", "/v0/decisions/{id}"),
    // §4.3
    ("POST", "/v0/predict"),
    ("POST", "/v0/decide"),
    // §4.4
    ("GET", "/v0/principles"),
    ("GET", "/v0/principles/{id}"),
    ("POST", "/v0/principles:evaluate"),
    ("POST", "/v0/principles:rederive"),
    ("GET", "/v0/contradictions"),
    // §4.5, §4.6, §4.7
    ("GET", "/v0/questions"),
    ("GET", "/v0/autonomy"),
    ("GET", "/v0/explain/{event_id}"),
    // §4.8
    ("POST", "/v0/verify"),
    ("POST", "/v0/export"),
    ("POST", "/v0/import"),
    ("POST", "/v0/anchor"),
    // §4.8b
    ("GET", "/v0/training/policy"),
    ("POST", "/v0/datasets:preview"),
    ("POST", "/v0/datasets"),
    ("GET", "/v0/datasets"),
    ("GET", "/v0/datasets/{id}"),
    ("POST", "/v0/models"),
    // §4.8c
    ("POST", "/v0/sources:scan"),
    ("GET", "/v0/candidates"),
    ("GET", "/v0/compile/targets"),
    ("POST", "/v0/compile:preview"),
    ("GET", "/v0/compile/drift"),
    // §4.9
    ("GET", "/v0/jobs/{id}"),
];

/// Where a request goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Ships,
    OwnerOnly,
    NotInSubset,
}

/// The group of a concrete request (method, path without query).
pub fn classify(method: &str, path: &str) -> Group {
    let under = |prefix: &str| {
        path == prefix
            || path
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    if OWNER_ONLY_PREFIXES.iter().any(|p| under(p)) {
        return Group::OwnerOnly;
    }
    let hit = |routes: &[Route]| {
        routes
            .iter()
            .any(|(m, t)| (*m == "*" || *m == method) && matches(t, path))
    };
    if hit(OWNER_ONLY) {
        Group::OwnerOnly
    } else if hit(SHIPS) {
        Group::Ships
    } else {
        Group::NotInSubset
    }
}

/// Whether `path` fits `template`: literals match exactly, a `{name}`
/// placeholder matches one or more characters other than `/` and `:`.
fn matches(template: &str, path: &str) -> bool {
    let (t, p) = (template.as_bytes(), path.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < t.len() {
        if t[i] == b'{' {
            match t[i..].iter().position(|&c| c == b'}') {
                Some(close) => i += close + 1,
                None => return false,
            }
            let start = j;
            while j < p.len() && p[j] != b'/' && p[j] != b':' {
                j += 1;
            }
            if j == start {
                return false;
            }
        } else {
            if j >= p.len() || p[j] != t[i] {
                return false;
            }
            i += 1;
            j += 1;
        }
    }
    j == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_match_one_segment() {
        assert!(matches("/v0/decisions/{id}", "/v0/decisions/x1"));
        assert!(!matches("/v0/decisions/{id}", "/v0/decisions/"));
        assert!(!matches("/v0/decisions/{id}", "/v0/decisions/a/b"));
        assert!(!matches("/v0/principles/{id}", "/v0/principles/x1:split"));
        assert!(matches(
            "/v0/principles/{id}:split",
            "/v0/principles/x1:split"
        ));
        assert!(!matches("/v0/health", "/v0/health/"));
        assert!(!matches("/v0/health", "/v0/healt"));
    }

    #[test]
    fn prefixes_do_not_match_lookalikes() {
        assert_eq!(classify("GET", "/v0/settingsx"), Group::NotInSubset);
        assert_eq!(classify("GET", "/v0/settings/a/b"), Group::OwnerOnly);
        assert_eq!(classify("GET", "/v0/tokens"), Group::OwnerOnly);
    }
}

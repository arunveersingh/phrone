//! specs/D1 R16 (only the daemon holds secrets; decision 039 §5,
//! specs/C2d "Limits"): with known secrets seeded, no response of any route
//! carries the master key, a content key, or a keyed fingerprint; and R19:
//! no turn text either.

mod common;

use common::*;
use phrone_core::keys::KeyRing;
use serde_json::json;

fn encodings(secret: &[u8]) -> Vec<Vec<u8>> {
    let mut v = vec![
        secret.to_vec(),
        hex(secret).into_bytes(),
        hex(secret).to_uppercase().into_bytes(),
    ];
    // Standard base64, without a dependency.
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut b64 = Vec::new();
    for ch in secret.chunks(3) {
        let n = (u32::from(ch[0]) << 16)
            | (u32::from(*ch.get(1).unwrap_or(&0)) << 8)
            | u32::from(*ch.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= ch.len() {
                b64.push(T[((n >> (18 - 6 * i)) & 63) as usize]);
            } else {
                b64.push(b'=');
            }
        }
    }
    // Any 16-character window of the base64 is enough to leak most of it.
    v.push(b64[..16].to_vec());
    v
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn no_route_leaks_seeded_secrets() {
    let mut fx = Fx::bare();
    // Seed before the daemon starts: a content key for the session the turns
    // will use, and a fingerprint secret (its keyed fingerprint is known).
    let (content_key, fingerprint) = {
        let mut k = KeyRing::open(&fx.path("keys.db"), master()).expect("keys");
        let (_, key) = k.key_for("turn:cc:s1").expect("key_for");
        let fp = k
            .fingerprint("prn_owner", "text", b"seed")
            .expect("fingerprint");
        (key, fp)
    };
    fx.start();
    let text = "phrone-d1-secret-turn-text-\u{00e9}";
    let mut responses: Vec<Resp> = Vec::new();
    let mut c = fx.conn();
    responses.push(c.turn(&turn_body("t1", "cc", "s1", "owner", text)));
    responses.push(c.turn(&turn_body("t2", "cc", "s1", "agent", text)));
    responses.push(c.turn(&turn_body("t1", "cc", "s1", "owner", text))); // duplicate
    responses.push(c.turn_seq(Some(77), &turn_body("t3", "cc", "s1", "owner", text)));
    let mut bad = turn_body("t4", "cc", "s1", "owner", text);
    bad["caller"] = json!({"verified": true});
    responses.push(c.turn(&bad));
    responses.push(c.get("/v0/health"));
    for (m, p) in [
        ("GET", "/v0/settings"),
        ("GET", "/v0/settings/keys"),
        ("GET", "/v0/registry"),
        ("GET", "/v0/tokens"),
        ("POST", "/v0/tokens"),
        ("POST", "/v0/export"),
        ("GET", "/v0/events"),
        ("GET", "/v0/events/x1"),
        ("POST", "/v0/verify"),
        ("GET", "/v0/keys"),
        ("POST", "/v0/decisions/x1/forget"),
        ("GET", "/v0/decisions/x1/forget/preview"),
        ("GET", "/v0/nope"),
    ] {
        let body = json!({"include_content": true});
        let b = (m != "GET").then_some(&body);
        responses.push(c.send(&request(m, p, &[("Phrone-Seq", "3".into())], b)));
    }
    c.close();
    // Unverified and wrong-user callers too.
    let mut u = fx.conn_other();
    responses.push(u.turn(&turn_body("u1", "cc", "s1", "owner", text)));
    responses.push(u.get("/v0/health"));
    u.close();
    let mut w = fx.conn_as(Some(phroned::Peer {
        uid: own_uid().wrapping_add(1),
        pid: 1,
    }));
    responses.push(w.get("/v0/health"));
    w.close();
    fx.stop();

    let mut needles: Vec<(&str, Vec<u8>)> = Vec::new();
    for e in encodings(&[MASTER; 32]) {
        needles.push(("master key", e));
    }
    for e in encodings(&content_key) {
        needles.push(("content key", e));
    }
    needles.push(("keyed fingerprint", fingerprint.clone().into_bytes()));
    let fp_hex = fingerprint.trim_start_matches("hmac-sha256:").to_string();
    needles.push(("keyed fingerprint hex", fp_hex.into_bytes()));
    needles.push(("turn text", text.as_bytes().to_vec()));
    let mut hits = Vec::new();
    for r in &responses {
        for (what, n) in &needles {
            if contains(&r.raw, n) {
                hits.push(format!("{what} in response {}", r.text()));
            }
        }
    }
    assert!(hits.is_empty(), "{}", hits.join("\n"));
    assert!(
        responses.iter().any(|r| r.status == 201),
        "nothing was stored at all"
    );
}

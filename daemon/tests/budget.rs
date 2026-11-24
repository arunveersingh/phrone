//! specs/D1 R22 (budget; decision 037, harness §4): connect-to-response of
//! `POST /v0/turns` over 1,000 turns from one client, p99 ≤ 50 ms. Prints
//! p50 and p99 for the design results. Needs a bound socket (Q11).

mod common;

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use common::*;
use phroned::Daemon;

#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn turn_append_p99_under_50ms() {
    let fx = Fx::bare();
    let r = Daemon::start(fx.config()).expect("start");
    let sock = fx.path("run").join("phrone.sock");
    let mut times = Vec::with_capacity(1000);
    for i in 0..1000 {
        let req = request(
            "POST",
            "/v0/turns",
            &[("Phrone-Seq", "1".into())],
            Some(&turn_body(
                &format!("b{i}"),
                "cc",
                "s1",
                "owner",
                &format!("budget turn {i}"),
            )),
        );
        // One hook call: connect, one write, one response.
        let t0 = Instant::now();
        let mut s = UnixStream::connect(&sock).expect("connect");
        s.write_all(&req).expect("write");
        let resp = read_response(&mut s).expect("response");
        let dt = t0.elapsed();
        assert_eq!(resp.status, 201, "{}", resp.text());
        times.push(dt);
    }
    times.sort();
    let p = |q: f64| times[((times.len() as f64 * q).ceil() as usize).min(times.len()) - 1];
    let (p50, p99) = (p(0.50), p(0.99));
    println!(
        "D1 R22 budget: POST /v0/turns connect-to-response over 1000 turns: p50 = {p50:?}, p99 = {p99:?}"
    );
    r.stop();
    assert!(p99 <= Duration::from_millis(50), "p99 {p99:?} over 50 ms");
}

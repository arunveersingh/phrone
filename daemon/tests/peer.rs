//! specs/D1 R8 (peer credentials; decisions 026, 051 §4, T1) and the real
//! peer source of R9.

mod common;

use std::os::unix::net::UnixStream;
use std::time::Duration;

use common::*;
use phroned::peer::{OsPeerSource, exe_of};
use phroned::{Peer, PeerSource};

#[test]
fn wrong_uid_refused() {
    let mut fx = Fx::new();
    let other_uid = own_uid().wrapping_add(1);
    let mut c = fx.conn_as(Some(Peer {
        uid: other_uid,
        pid: SHIM_PID,
    }));
    // Every request on that connection, reads included.
    c.get("/v0/health").assert_problem(403, "wrong-user");
    c.turn_seq(Some(1), &turn_body("t1", "cc", "s1", "owner", "x"))
        .assert_problem(403, "wrong-user");
    c.turn_seq(Some(1), &turn_body("t2", "cc", "s1", "agent", "x"))
        .assert_problem(403, "wrong-user");
    c.close();
    let h = fx.health();
    assert_eq!(refused(&h, "wrong-user"), 3, "{:?}", h.refused);
    assert_eq!(h.turns, Default::default());
    // Root is another user too.
    if own_uid() != 0 {
        let mut c = fx.conn_as(Some(Peer { uid: 0, pid: 1 }));
        c.turn_seq(Some(1), &turn_body("t3", "cc", "s1", "owner", "x"))
            .assert_problem(403, "wrong-user");
        c.close();
    }
    assert!(
        fx.turn_statements().is_empty(),
        "a wrong-user turn was stored"
    );
}

#[test]
fn no_credentials_closes_after_one_403() {
    let mut fx = Fx::new();
    let mut c = fx.conn_as(None);
    c.turn_seq(Some(1), &turn_body("t1", "cc", "s1", "owner", "x"))
        .assert_problem(403, "no-peer-credentials");
    assert!(
        c.closed_within(Duration::from_secs(3)),
        "connection kept open after no-peer-credentials"
    );
    drop(c);
    let h = fx.health();
    assert_eq!(refused(&h, "no-peer-credentials"), 1, "{:?}", h.refused);
    assert!(fx.turn_statements().is_empty());
}

#[test]
fn peer_read_before_any_request() {
    // R8: the peer is read when the connection is accepted, before any
    // request: a connection that sends nothing still consults the source.
    let fx = Fx::new();
    let before = fx.peers.peer_calls();
    let c = fx.conn();
    let t0 = std::time::Instant::now();
    while fx.peers.peer_calls() == before && t0.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        fx.peers.peer_calls(),
        before + 1,
        "peer credentials not read before the first request"
    );
    drop(c);
}

#[test]
fn real_peer_of_socketpair_is_own_uid_and_pid() {
    let (a, b) = UnixStream::pair().expect("pair");
    let p = OsPeerSource
        .peer(&a)
        .expect("peer credentials of a socket pair");
    assert_eq!(p.uid, own_uid());
    assert_eq!(p.pid, std::process::id());
    let q = OsPeerSource.peer(&b).expect("peer of the other end");
    assert_eq!(q, p);
}

#[test]
fn real_exe_of_own_pid_is_current_exe() {
    let want = std::fs::canonicalize(std::env::current_exe().expect("current_exe")).expect("canon");
    let got = OsPeerSource
        .exe(std::process::id())
        .expect("exe of own pid");
    assert_eq!(std::fs::canonicalize(got).expect("canon"), want);
    let got = exe_of(std::process::id()).expect("exe_of own pid");
    assert_eq!(std::fs::canonicalize(got).expect("canon"), want);
    assert!(exe_of(0).is_err(), "exe_of(0)");
}

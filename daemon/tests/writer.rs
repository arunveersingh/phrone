//! specs/D1 R1 (every write through one writer, in one order) and I1
//! (chain integrity): 16 connections × 50 turns at once.

mod common;

use std::collections::BTreeMap;

use common::*;

#[test]
fn concurrent_writes_one_order_chain_verifies() {
    const THREADS: usize = 16;
    const TURNS: usize = 50;
    let mut fx = Fx::new();
    let conns: Vec<Conn> = (0..THREADS).map(|_| fx.conn()).collect();
    std::thread::scope(|s| {
        for (t, mut c) in conns.into_iter().enumerate() {
            s.spawn(move || {
                for i in 0..TURNS {
                    let body = turn_body(
                        &format!("w{t}-{i}"),
                        "cc",
                        &format!("sess-{t}"),
                        if i % 3 == 0 { "agent" } else { "owner" },
                        &format!("thread {t} turn {i}"),
                    );
                    c.stored(&body);
                }
                c.close();
            });
        }
    });
    let ts = fx.stored_turns();
    assert_eq!(ts.len(), THREADS * TURNS, "every acknowledged turn stored");
    // One order: store seqs are 1..=n with no gap.
    let seqs: Vec<u64> = ts.iter().map(|t| t.seq).collect();
    assert_eq!(seqs, (1..=(THREADS * TURNS) as u64).collect::<Vec<_>>());
    // Per connection, the order it sent in.
    let mut last: BTreeMap<String, usize> = BTreeMap::new();
    for t in &ts {
        let (_, i) = t
            .turn_id
            .trim_start_matches('w')
            .split_once('-')
            .expect("id");
        let i: usize = i.parse().expect("n");
        if let Some(prev) = last.insert(t.session_id.clone(), i) {
            assert!(i > prev, "{}: turn {i} stored after {prev}", t.session_id);
        }
        assert_eq!(t.text, format!("thread {} turn {i}", &t.session_id[5..]));
    }
    // I1: the chain verifies.
    let tl = open_turnlog(&fx.home);
    let head = tl.store().verify().expect("turns.db chain verifies");
    assert_eq!(head.count, (THREADS * TURNS) as u64);
}

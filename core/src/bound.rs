//! Limits on the fold's loops (specs/C4d). With correct code no limit is
//! ever reached (proofs in specs/C4d/design.md §2); a limit turns a fault
//! that would loop forever into an error at once.

/// R1: passes `Fold::derive` may run over `objects` objects: 2n + 1.
pub fn derive_passes(objects: usize) -> usize {
    objects.saturating_mul(2).saturating_add(1)
}

/// R2: steps `Fold::reaches` may take over `objects` objects: n + 1.
pub fn search_steps(objects: usize) -> usize {
    objects.saturating_add(1)
}

/// A loop counter (R5): `spend` succeeds `limit` times, then fails.
#[derive(Debug)]
pub struct Budget {
    what: &'static str,
    limit: usize,
    used: usize,
}

impl Budget {
    pub fn new(what: &'static str, limit: usize) -> Budget {
        Budget {
            what,
            limit,
            used: 0,
        }
    }

    /// One more step. An error once `limit` steps have been taken.
    pub fn spend(&mut self) -> Result<(), String> {
        if self.used >= self.limit {
            return Err(format!(
                "{} within {} (C4d bound: a fault in the fold)",
                self.what, self.limit
            ));
        }
        self.used += 1;
        Ok(())
    }
}

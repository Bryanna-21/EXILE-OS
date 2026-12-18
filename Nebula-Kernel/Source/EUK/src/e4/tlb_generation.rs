//! Per-address-space TLB generation tracking (F4).
//!
//! Every translation change bumps the space's epoch. A CPU is *synchronized* when the
//! epoch it last flushed at equals the current one. Activating a space on a CPU that is
//! not synchronized requires a flush (a CR3 load provides it for non-global entries).
//! CPUs on which the space is currently active must additionally be told to
//! invalidate (remote shootdown); that is recorded as `remote_pending` and is only
//! cleared by an explicit acknowledgement. F4 does not implement the IPI: the hook is
//! `tlb::ShootdownHook`, and with no implementation the pending bits simply stay set.
use super::{
    MAX_CPUS,
    generation::{Epoch, GenerationError},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlbGenError {
    BadCpu,
    Exhausted,
    AlreadyActive,
    NotActive,
    /// Other CPUs still owe an invalidation for this space.
    RemotePending,
}

impl From<GenerationError> for TlbGenError {
    fn from(_: GenerationError) -> Self {
        Self::Exhausted
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TlbGeneration {
    epoch: Epoch,
    seen: [Epoch; MAX_CPUS],
    active: u8,
    remote_pending: u8,
}

const _: () = assert!(MAX_CPUS <= 8, "cpu masks are u8");

fn bit(cpu: u8) -> Result<u8, TlbGenError> {
    if (cpu as usize) < MAX_CPUS {
        Ok(1 << cpu)
    } else {
        Err(TlbGenError::BadCpu)
    }
}

impl TlbGeneration {
    pub const fn new() -> Self {
        Self {
            epoch: Epoch::ZERO,
            seen: [Epoch::ZERO; MAX_CPUS],
            active: 0,
            remote_pending: 0,
        }
    }
    pub const fn epoch(&self) -> Epoch {
        self.epoch
    }
    pub const fn active_mask(&self) -> u8 {
        self.active
    }
    pub const fn remote_pending(&self) -> u8 {
        self.remote_pending
    }
    pub fn seen_by(&self, cpu: u8) -> Result<Epoch, TlbGenError> {
        bit(cpu)?;
        Ok(self.seen[cpu as usize])
    }
    pub fn is_synced(&self, cpu: u8) -> Result<bool, TlbGenError> {
        Ok(self.seen_by(cpu)? == self.epoch)
    }

    /// Records that translations changed. Every *other* CPU where the space is active
    /// now owes an invalidation. The local CPU is not marked synced here: the caller
    /// marks it with [`complete_local`](Self::complete_local) only after its
    /// invalidation really succeeded.
    pub fn begin_change(&mut self, local_cpu: u8) -> Result<Epoch, TlbGenError> {
        let local = bit(local_cpu)?;
        let new = self.epoch.bump()?;
        self.remote_pending |= self.active & !local;
        Ok(new)
    }

    /// The local CPU has flushed what `begin_change` announced.
    pub fn complete_local(&mut self, cpu: u8, epoch: Epoch) -> Result<(), TlbGenError> {
        bit(cpu)?;
        if epoch == self.epoch {
            self.seen[cpu as usize] = epoch;
        }
        Ok(())
    }

    /// Marks `cpu` as running the space. Returns whether it must flush first.
    pub fn activate(&mut self, cpu: u8) -> Result<bool, TlbGenError> {
        let b = bit(cpu)?;
        if self.active & b != 0 {
            return Err(TlbGenError::AlreadyActive);
        }
        self.active |= b;
        Ok(self.seen[cpu as usize] != self.epoch)
    }

    pub fn deactivate(&mut self, cpu: u8) -> Result<(), TlbGenError> {
        let b = bit(cpu)?;
        if self.active & b == 0 {
            return Err(TlbGenError::NotActive);
        }
        self.active &= !b;
        // An inactive CPU needs no shootdown; its `seen` epoch is now stale, so it
        // will flush on its next activation.
        self.remote_pending &= !b;
        Ok(())
    }

    /// A remote CPU confirms it invalidated up to the current epoch.
    pub fn acknowledge_remote(&mut self, cpu: u8) -> Result<(), TlbGenError> {
        let b = bit(cpu)?;
        self.remote_pending &= !b;
        self.seen[cpu as usize] = self.epoch;
        Ok(())
    }
}

impl Default for TlbGeneration {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_makes_other_cpus_stale_and_marks_active_remotes_pending() {
        let mut g = TlbGeneration::new();
        assert_eq!(g.activate(0), Ok(false), "fresh space needs no flush");
        g.complete_local(0, g.epoch()).unwrap();
        g.activate(1).unwrap();
        let e = g.begin_change(0).unwrap();
        assert_eq!(e.get(), 1);
        assert_eq!(
            g.remote_pending(),
            0b10,
            "cpu1 is active and must invalidate"
        );
        assert!(
            !g.is_synced(0).unwrap(),
            "local not synced until completion"
        );
        g.complete_local(0, e).unwrap();
        assert!(g.is_synced(0).unwrap() && !g.is_synced(1).unwrap());
        g.acknowledge_remote(1).unwrap();
        assert_eq!((g.remote_pending(), g.is_synced(1).unwrap()), (0, true));
    }

    #[test]
    fn stale_completion_cannot_mark_a_newer_epoch_synced() {
        let mut g = TlbGeneration::new();
        let first = g.begin_change(0).unwrap();
        let _second = g.begin_change(0).unwrap();
        g.complete_local(0, first).unwrap();
        assert!(
            !g.is_synced(0).unwrap(),
            "flush for epoch 1 does not cover epoch 2"
        );
    }

    #[test]
    fn reactivation_after_changes_requires_a_flush_and_drops_pending() {
        let mut g = TlbGeneration::new();
        g.activate(1).unwrap();
        g.begin_change(0).unwrap();
        assert_eq!(g.remote_pending(), 0b10);
        g.deactivate(1).unwrap();
        assert_eq!(g.remote_pending(), 0, "inactive cpu owes nothing now");
        assert_eq!(g.activate(1), Ok(true), "but must flush when it returns");
        g.complete_local(1, g.epoch()).unwrap();
        g.deactivate(1).unwrap();
        assert_eq!(g.activate(1), Ok(false));
    }

    #[test]
    fn misuse_is_reported() {
        let mut g = TlbGeneration::new();
        assert_eq!(g.activate(8), Err(TlbGenError::BadCpu));
        g.activate(2).unwrap();
        assert_eq!(g.activate(2), Err(TlbGenError::AlreadyActive));
        assert_eq!(g.deactivate(3), Err(TlbGenError::NotActive));
        assert_eq!(g.begin_change(9), Err(TlbGenError::BadCpu));
        assert_eq!(g.seen_by(8), Err(TlbGenError::BadCpu));
    }
}

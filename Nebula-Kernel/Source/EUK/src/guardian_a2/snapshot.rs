//! Consistent point-in-time snapshots of monitor state.
//! SPDX-License-Identifier: Apache-2.0
//!
//! `Monitor::snapshot` takes `&self`, so the copy cannot be torn by a
//! concurrent mutation (the borrow checker forbids it). `is_consistent`
//! re-checks the internal arithmetic, and `fingerprint` binds the fields so two
//! snapshots can be compared without trusting a field-by-field copy.

use super::error::{A2Error, Result};
use super::handoff::GrantLevel;
use super::monitor::{Monitor, Phase};
use super::policy::EnforcementMode;
use super::types::{Digest256, JOURNAL_CAPACITY, MAX_REGIONS};
use crate::guardian::boot::digest::sha256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub phase: Phase,
    pub mode: EnforcementMode,
    pub policy_generation: u64,
    pub grant: Option<GrantLevel>,
    pub regions: usize,
    pub by_state: [usize; 6],
    pub journal_len: usize,
    pub journal_next_seq: u64,
    pub journal_evicted: u64,
    pub journal_refused: u64,
    pub unread_critical: usize,
    pub journal_fault: bool,
}

impl Snapshot {
    pub fn is_consistent(&self) -> bool {
        let total = self
            .by_state
            .iter()
            .try_fold(0usize, |a, n| a.checked_add(*n));
        let seq_ok = u64::try_from(self.journal_len)
            .map(|l| l <= self.journal_next_seq)
            .unwrap_or(false);
        total == Some(self.regions)
            && self.by_state.first() == Some(&0)
            && self.regions <= MAX_REGIONS
            && self.journal_len <= JOURNAL_CAPACITY
            && self.unread_critical <= self.journal_len
            && seq_ok
            && (self.phase == Phase::Active) == self.grant.is_some()
    }

    pub fn fingerprint(&self) -> Result<Digest256> {
        let mut buf = [0u8; 128];
        let mut off = 0usize;
        let mut put = |bytes: &[u8]| -> Result<()> {
            let end = off
                .checked_add(bytes.len())
                .ok_or(A2Error::InvariantViolated)?;
            buf.get_mut(off..end)
                .ok_or(A2Error::InvariantViolated)?
                .copy_from_slice(bytes);
            off = end;
            Ok(())
        };
        put(&[self.phase as u8, self.mode as u8])?;
        put(&[match self.grant {
            None => 0,
            Some(GrantLevel::Verified) => 1,
            Some(GrantLevel::Restricted) => 2,
        }])?;
        put(&[u8::from(self.journal_fault)])?;
        put(&self.policy_generation.to_le_bytes())?;
        put(&(self.regions as u64).to_le_bytes())?;
        for n in &self.by_state {
            put(&(*n as u64).to_le_bytes())?;
        }
        put(&(self.journal_len as u64).to_le_bytes())?;
        put(&self.journal_next_seq.to_le_bytes())?;
        put(&self.journal_evicted.to_le_bytes())?;
        put(&self.journal_refused.to_le_bytes())?;
        put(&(self.unread_critical as u64).to_le_bytes())?;
        let used = buf.get(..off).ok_or(A2Error::InvariantViolated)?;
        sha256(used)
            .map(Digest256)
            .map_err(|_| A2Error::InvariantViolated)
    }
}

impl Monitor {
    pub fn snapshot(&self) -> Snapshot {
        let mut by_state = [0usize; 6];
        for spec in self.registry.iter() {
            if let Some(state) = self.trust_of(spec.id())
                && let Some(c) = by_state.get_mut(usize::from(state.id()))
            {
                *c = c.saturating_add(1);
            }
        }
        Snapshot {
            phase: self.phase,
            mode: self.policy.mode(),
            policy_generation: self.policy.generation().get(),
            grant: self.grant.map(|g| g.level()),
            regions: self.registry.len(),
            by_state,
            journal_len: self.journal.len(),
            journal_next_seq: self.journal.next_seq(),
            journal_evicted: self.journal.evicted(),
            journal_refused: self.journal.refused(),
            unread_critical: self.journal.unread_critical(),
            journal_fault: self.journal_fault,
        }
    }
}

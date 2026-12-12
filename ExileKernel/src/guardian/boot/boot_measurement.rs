//! Bounded boot-measurement log.
//! SPDX-License-Identifier: Apache-2.0
//!
//! WHAT THIS IS: an append-only, fixed-capacity, in-memory record of boot-trust
//! events (image digest, verification result, trust-anchor identity, state
//! transitions), chained with SHA-256 so accidental mutation or truncation is
//! detectable by `verify_chain`.
//!
//! WHAT THIS IS NOT:
//!   * Not attestation. There is no TPM, no hardware root and no remote
//!     verifier; the chain head lives in ordinary kernel memory and anyone who
//!     can write that memory can recompute the chain.
//!   * Not proof of authenticity. A measured digest says what was seen, not
//!     whether it was authorised; only a `Verified` result (signature under a
//!     trusted key) says that, and the log merely records that result.
//!
//! The public API is append-only: there is no mutable access to records, no
//! removal, and no clearing. A full log returns `CapacityExhausted` and never
//! overwrites.

use super::digest::{Digest, sha256};
use super::error::{BootTrustError, Result};
use super::image::ImageIdentity;
use super::image_verify::VerificationOutcome;
use super::signature::StatementBuf;
use super::trust::TrustState;
use super::trust_anchor::TrustAnchorId;

pub const MAX_MEASUREMENTS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeasuredResult {
    Verified,
    NotVerified,
    Failed(BootTrustError),
}

impl From<VerificationOutcome> for MeasuredResult {
    fn from(o: VerificationOutcome) -> Self {
        match o {
            VerificationOutcome::Verified => Self::Verified,
            VerificationOutcome::NotVerified => Self::NotVerified,
            VerificationOutcome::Failed(e) => Self::Failed(e),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum MeasurementEvent {
    /// A digest was computed over this image identity (measurement only).
    ImageMeasured {
        identity: ImageIdentity,
        digest: Digest,
    },
    /// Verification finished with `result`; `anchor` names the trust anchor
    /// whose key store was consulted.
    VerificationResult {
        identity: ImageIdentity,
        anchor: TrustAnchorId,
        result: MeasuredResult,
    },
    StateTransition {
        from: TrustState,
        to: TrustState,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct MeasurementRecord {
    seq: u32,
    event: MeasurementEvent,
    chain: [u8; 32],
}

impl MeasurementRecord {
    pub fn seq(&self) -> u32 {
        self.seq
    }

    pub fn event(&self) -> &MeasurementEvent {
        &self.event
    }

    /// Chain value after this record.
    pub fn chain(&self) -> &[u8; 32] {
        &self.chain
    }
}

fn encode(prev: &[u8; 32], seq: u32, event: &MeasurementEvent) -> Result<StatementBuf> {
    let mut b = StatementBuf::new();
    b.push(prev)?;
    b.push(&seq.to_le_bytes())?;
    match event {
        MeasurementEvent::ImageMeasured { identity, digest } => {
            b.push(&[1])?;
            b.push(identity.as_bytes())?;
            b.push(&[digest.algorithm().id()])?;
            b.push(digest.as_bytes())?;
        }
        MeasurementEvent::VerificationResult {
            identity,
            anchor,
            result,
        } => {
            b.push(&[2])?;
            b.push(identity.as_bytes())?;
            b.push(anchor.as_bytes())?;
            match result {
                MeasuredResult::Verified => b.push(&[0, 0])?,
                MeasuredResult::NotVerified => b.push(&[1, 0])?,
                MeasuredResult::Failed(e) => b.push(&[2, e.code()])?,
            }
        }
        MeasurementEvent::StateTransition { from, to } => {
            b.push(&[3, from.id(), to.id()])?;
        }
    }
    Ok(b)
}

#[derive(Debug)]
pub struct MeasurementLog {
    records: [Option<MeasurementRecord>; MAX_MEASUREMENTS],
    len: usize,
    head: [u8; 32],
}

impl Default for MeasurementLog {
    fn default() -> Self {
        Self::new()
    }
}

impl MeasurementLog {
    pub const fn new() -> Self {
        Self {
            records: [None; MAX_MEASUREMENTS],
            len: 0,
            head: [0u8; 32],
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub const fn capacity(&self) -> usize {
        MAX_MEASUREMENTS
    }

    pub fn remaining(&self) -> usize {
        MAX_MEASUREMENTS.saturating_sub(self.len)
    }

    /// Current chain head (all zero for an empty log).
    pub fn chain_head(&self) -> &[u8; 32] {
        &self.head
    }

    pub fn iter(&self) -> impl Iterator<Item = &MeasurementRecord> {
        self.records.iter().flatten()
    }

    /// Appends an event and returns its sequence number. A full log is an error.
    pub fn record(&mut self, event: MeasurementEvent) -> Result<u32> {
        if self.len >= MAX_MEASUREMENTS {
            return Err(BootTrustError::CapacityExhausted);
        }
        let seq = u32::try_from(self.len).map_err(|_| BootTrustError::CapacityExhausted)?;
        let encoded = encode(&self.head, seq, &event)?;
        let chain = sha256(encoded.as_bytes())?;
        let slot = self
            .records
            .get_mut(self.len)
            .ok_or(BootTrustError::CapacityExhausted)?;
        *slot = Some(MeasurementRecord { seq, event, chain });
        self.len = self
            .len
            .checked_add(1)
            .ok_or(BootTrustError::CapacityExhausted)?;
        self.head = chain;
        Ok(seq)
    }

    /// Recomputes the whole chain. `false` means the log was altered or is
    /// internally inconsistent (accidental corruption detection only).
    pub fn verify_chain(&self) -> bool {
        let mut prev = [0u8; 32];
        let mut count = 0usize;
        for rec in self.iter() {
            let Ok(expected_seq) = u32::try_from(count) else {
                return false;
            };
            if rec.seq != expected_seq {
                return false;
            }
            let Ok(encoded) = encode(&prev, rec.seq, &rec.event) else {
                return false;
            };
            let Ok(chain) = sha256(encoded.as_bytes()) else {
                return false;
            };
            if chain != rec.chain {
                return false;
            }
            prev = chain;
            count = match count.checked_add(1) {
                Some(c) => c,
                None => return false,
            };
        }
        count == self.len && prev == self.head
    }

    /// Test-only: flips a stored chain byte to prove corruption is detected.
    #[cfg(test)]
    pub(super) fn corrupt_for_test(&mut self, index: usize) {
        if let Some(Some(rec)) = self.records.get_mut(index) {
            rec.chain[0] ^= 0xFF;
        }
    }
}

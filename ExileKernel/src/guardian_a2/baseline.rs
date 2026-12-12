//! Per-region baselines with compare-and-swap, staged updates.
//! SPDX-License-Identifier: Apache-2.0
//!
//! A baseline cannot be replaced silently: replacement is a two-step,
//! compare-and-swap protocol. `stage` needs the CURRENT baseline value (so a
//! caller that does not know it cannot replace it) and records the exact
//! expected NEXT value; the baseline only changes when memory later measures to
//! precisely that value (`commit`). Anything else that differs is a violation.

use super::error::{A2Error, Result};
use super::types::{Digest256, Generation, MAX_REGIONS, RegionId};

#[derive(Debug, Clone, Copy)]
pub struct Baseline {
    current: Digest256,
    pending: Option<Digest256>,
    generation: Generation,
}

impl Baseline {
    pub const fn current(&self) -> &Digest256 {
        &self.current
    }

    pub const fn pending(&self) -> Option<&Digest256> {
        self.pending.as_ref()
    }

    pub const fn generation(&self) -> Generation {
        self.generation
    }
}

/// A request to move a region's baseline from `expected_current` to `next`.
#[derive(Debug, Clone, Copy)]
pub struct UpdateTicket {
    pub id: RegionId,
    pub expected_current: Digest256,
    pub next: Digest256,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    Current,
    Pending,
    Neither,
}

#[derive(Debug)]
pub struct BaselineStore {
    slots: [Option<Baseline>; MAX_REGIONS],
}

impl BaselineStore {
    pub const fn new() -> Self {
        Self {
            slots: [None; MAX_REGIONS],
        }
    }

    pub fn get(&self, slot: usize) -> Option<&Baseline> {
        self.slots.get(slot).and_then(|s| s.as_ref())
    }

    /// First baseline only; an existing baseline is never overwritten here.
    pub fn establish(&mut self, slot: usize, value: Digest256) -> Result<()> {
        let cell = self.slots.get_mut(slot).ok_or(A2Error::RegionNotFound)?;
        if cell.is_some() {
            return Err(A2Error::BaselineExists);
        }
        *cell = Some(Baseline {
            current: value,
            pending: None,
            generation: Generation::ZERO,
        });
        Ok(())
    }

    /// Compare-and-swap staging. Fails with `BaselineStale` unless
    /// `ticket.expected_current` equals the stored baseline.
    pub fn stage(&mut self, slot: usize, ticket: &UpdateTicket) -> Result<()> {
        let b = self
            .slots
            .get_mut(slot)
            .and_then(|s| s.as_mut())
            .ok_or(A2Error::NoBaseline)?;
        if !b.current.ct_eq(&ticket.expected_current) {
            return Err(A2Error::BaselineStale);
        }
        b.pending = Some(ticket.next);
        Ok(())
    }

    pub fn cancel(&mut self, slot: usize) -> Result<()> {
        let b = self
            .slots
            .get_mut(slot)
            .and_then(|s| s.as_mut())
            .ok_or(A2Error::NoBaseline)?;
        if b.pending.take().is_none() {
            return Err(A2Error::UpdateNotPending);
        }
        Ok(())
    }

    /// Promotes the staged value; the generation only ever increases.
    pub fn commit(&mut self, slot: usize) -> Result<()> {
        let b = self
            .slots
            .get_mut(slot)
            .and_then(|s| s.as_mut())
            .ok_or(A2Error::NoBaseline)?;
        let next_gen = b.generation.next().ok_or(A2Error::GenerationExhausted)?;
        let next = b.pending.take().ok_or(A2Error::UpdateNotPending)?;
        b.current = next;
        b.generation = next_gen;
        Ok(())
    }

    pub fn classify(&self, slot: usize, binding: &Digest256) -> Result<Match> {
        let b = self.get(slot).ok_or(A2Error::NoBaseline)?;
        if b.current.ct_eq(binding) {
            return Ok(Match::Current);
        }
        match b.pending {
            Some(p) if p.ct_eq(binding) => Ok(Match::Pending),
            _ => Ok(Match::Neither),
        }
    }
}

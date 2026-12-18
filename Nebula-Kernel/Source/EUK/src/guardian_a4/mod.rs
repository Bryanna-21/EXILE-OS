//! GUARDIAN A4 — early boot initialization and enforcement gate.
//! SPDX-License-Identifier: Apache-2.0
//!
//! Dormant, allocation-free coordinator binding A3 authorization to the same
//! A1 session, validating the measurement chain, then activating A2 once.
//! It does not install itself in the boot path or claim hardware enforcement.
#![allow(dead_code)]

use crate::guardian::boot::boot_measurement::{MeasuredResult, MeasurementEvent};
use crate::guardian::boot::{BootTrustSession, TrustState};
use crate::guardian_a2::error::A2Error;
use crate::guardian_a2::handoff::Grant;
use crate::guardian_a2::{A1Evidence, Monitor, validate_evidence};
use crate::guardian_a3::authorization::BootAuthorization;

pub const EVENT_CAPACITY: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum InitState {
    Dormant = 0,
    Validating = 1,
    Active = 2,
    Failed = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum InitEventKind {
    ValidationStarted = 1,
    Activated = 2,
    Refused = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InitEvent {
    pub sequence: u8,
    pub kind: InitEventKind,
    pub reason: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitError {
    AlreadyStarted,
    A1NotVerified,
    AuthorizationMismatch,
    MeasurementChainInvalid,
    MissingVerifiedMeasurement,
    A2(A2Error),
    EventCapacityExhausted,
}

impl From<A2Error> for InitError {
    fn from(value: A2Error) -> Self {
        Self::A2(value)
    }
}

#[derive(Debug)]
pub struct InitJournal {
    entries: [Option<InitEvent>; EVENT_CAPACITY],
    len: usize,
}

impl InitJournal {
    pub const fn new() -> Self {
        Self {
            entries: [None; EVENT_CAPACITY],
            len: 0,
        }
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub const fn capacity(&self) -> usize {
        EVENT_CAPACITY
    }

    pub fn iter(&self) -> impl Iterator<Item = &InitEvent> {
        self.entries[..self.len].iter().filter_map(Option::as_ref)
    }

    fn append(&mut self, kind: InitEventKind, reason: u16) -> Result<(), InitError> {
        if self.len >= EVENT_CAPACITY {
            return Err(InitError::EventCapacityExhausted);
        }
        let sequence = u8::try_from(self.len).map_err(|_| InitError::EventCapacityExhausted)?;
        let slot = self
            .entries
            .get_mut(self.len)
            .ok_or(InitError::EventCapacityExhausted)?;
        *slot = Some(InitEvent {
            sequence,
            kind,
            reason,
        });
        self.len = self
            .len
            .checked_add(1)
            .ok_or(InitError::EventCapacityExhausted)?;
        Ok(())
    }
}

/// One-shot coordinator. The caller owns and supplies the A2 monitor.
#[derive(Debug)]
pub struct EarlyBoot {
    state: InitState,
    journal: InitJournal,
}

impl EarlyBoot {
    pub const fn new() -> Self {
        Self {
            state: InitState::Dormant,
            journal: InitJournal::new(),
        }
    }

    pub const fn state(&self) -> InitState {
        self.state
    }

    pub const fn journal(&self) -> &InitJournal {
        &self.journal
    }

    /// A failed attempt is terminal; trust inputs cannot be swapped and retried.
    pub fn initialize(
        &mut self,
        authorization: &BootAuthorization,
        session: &BootTrustSession,
        monitor: &mut Monitor,
    ) -> Result<Grant, InitError> {
        if self.state != InitState::Dormant {
            return Err(InitError::AlreadyStarted);
        }
        self.state = InitState::Validating;
        self.journal.append(InitEventKind::ValidationStarted, 0)?;

        let result = self.validate_and_activate(authorization, session, monitor);
        match result {
            Ok(grant) => {
                self.journal.append(InitEventKind::Activated, 0)?;
                self.state = InitState::Active;
                Ok(grant)
            }
            Err(error) => {
                let code = match error {
                    InitError::A2(e) => e.code(),
                    InitError::AuthorizationMismatch => 0xA401,
                    InitError::A1NotVerified => 0xA402,
                    InitError::MeasurementChainInvalid => 0xA403,
                    InitError::MissingVerifiedMeasurement => 0xA404,
                    InitError::EventCapacityExhausted => 0xA405,
                    InitError::AlreadyStarted => 0xA406,
                };
                let _ = self.journal.append(InitEventKind::Refused, code);
                self.state = InitState::Failed;
                Err(error)
            }
        }
    }

    fn validate_and_activate(
        &mut self,
        authorization: &BootAuthorization,
        session: &BootTrustSession,
        monitor: &mut Monitor,
    ) -> Result<Grant, InitError> {
        if session.state() != TrustState::Verified {
            return Err(InitError::A1NotVerified);
        }
        if !session.log().verify_chain() {
            return Err(InitError::MeasurementChainInvalid);
        }

        let mut verified = false;
        let mut measured = false;
        for record in session.log().iter() {
            match record.event() {
                MeasurementEvent::VerificationResult {
                    identity,
                    result: MeasuredResult::Verified,
                    ..
                } if *identity == authorization.identity() => {
                    verified = true;
                }
                MeasurementEvent::ImageMeasured { identity, .. }
                    if *identity == authorization.identity() =>
                {
                    measured = true;
                }
                _ => {}
            }
        }
        if !verified || !measured {
            return Err(InitError::AuthorizationMismatch);
        }

        let evidence = A1Evidence::from_session(session);
        let grant = validate_evidence(&evidence, false)?;
        monitor.activate(grant)?;
        Ok(grant)
    }
}

#[cfg(test)]
mod tests;

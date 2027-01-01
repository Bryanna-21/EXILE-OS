//! Bounded VT-d invalidation and requester quarantine contracts.
//!
//! This layer deliberately does not claim to implement Intel queued-invalidation
//! register programming. A hardware backend must implement the checked submit and
//! completion contract before translation can be activated. All waits are bounded;
//! an uncertain invalidation quarantines the affected requester.

use super::vtd::RequesterId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VtdInvalidation {
    GlobalIotlb,
    Domain { domain_id: u16 },
    Page { domain_id: u16, iova: u64 },
}

impl VtdInvalidation {
    pub fn validate(self) -> Result<Self, VtdInvalidationError> {
        match self {
            Self::GlobalIotlb => Ok(self),
            Self::Domain { domain_id } if domain_id != 0 => Ok(self),
            Self::Page { domain_id, iova }
                if domain_id != 0 && iova & 0xfff == 0 && iova < (1u64 << 48) =>
            {
                Ok(self)
            }
            _ => Err(VtdInvalidationError::InvalidRequest),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VtdInvalidationError {
    InvalidRequest,
    BackendFailure,
    Timeout,
    QuarantineCapacity,
    InvalidRequester,
}

pub trait VtdInvalidationBackend {
    fn submit(&mut self, request: VtdInvalidation) -> Result<(), VtdInvalidationError>;
    /// Must be a non-blocking completion-status read.
    fn is_complete(&mut self) -> Result<bool, VtdInvalidationError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VtdFault {
    pub requester: RequesterId,
    pub reason: u8,
    pub read: bool,
    pub write: bool,
    pub address: u64,
}

impl VtdFault {
    pub fn validate(self) -> Result<Self, VtdInvalidationError> {
        self.requester.validate().map_err(|_| VtdInvalidationError::InvalidRequester)?;
        if self.read == self.write {
            return Err(VtdInvalidationError::InvalidRequest);
        }
        Ok(self)
    }
}

/// Fixed-capacity quarantine list. Full capacity is fail-closed.
pub struct RequesterQuarantine<const N: usize> {
    entries: [Option<RequesterId>; N],
    len: usize,
}

impl<const N: usize> RequesterQuarantine<N> {
    pub const fn new() -> Self {
        Self { entries: [None; N], len: 0 }
    }

    pub fn quarantine(&mut self, requester: RequesterId) -> Result<(), VtdInvalidationError> {
        requester.validate().map_err(|_| VtdInvalidationError::InvalidRequester)?;
        if self.contains(requester) { return Ok(()); }
        if self.len == N { return Err(VtdInvalidationError::QuarantineCapacity); }
        self.entries[self.len] = Some(requester);
        self.len += 1;
        Ok(())
    }

    pub fn contains(&self, requester: RequesterId) -> bool {
        self.entries[..self.len].contains(&Some(requester))
    }

    pub const fn len(&self) -> usize { self.len }
    pub const fn is_empty(&self) -> bool { self.len == 0 }
}

/// Executes an invalidation with a strict poll budget. Any backend error or
/// timeout quarantines the affected requester before returning the failure.
pub fn invalidate_bounded<B: VtdInvalidationBackend, const N: usize>(
    backend: &mut B,
    quarantine: &mut RequesterQuarantine<N>,
    requester: RequesterId,
    request: VtdInvalidation,
    poll_budget: usize,
) -> Result<(), VtdInvalidationError> {
    requester.validate().map_err(|_| VtdInvalidationError::InvalidRequester)?;
    let request = request.validate()?;
    if quarantine.contains(requester) { return Err(VtdInvalidationError::BackendFailure); }
    if poll_budget == 0 {
        quarantine.quarantine(requester)?;
        return Err(VtdInvalidationError::Timeout);
    }
    if backend.submit(request).is_err() {
        quarantine.quarantine(requester)?;
        return Err(VtdInvalidationError::BackendFailure);
    }
    for _ in 0..poll_budget {
        match backend.is_complete() {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(_) => {
                quarantine.quarantine(requester)?;
                return Err(VtdInvalidationError::BackendFailure);
            }
        }
    }
    quarantine.quarantine(requester)?;
    Err(VtdInvalidationError::Timeout)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUESTER: RequesterId = RequesterId {
        segment: 0, bus: 0, device: 2, function: 0,
    };

    struct MockBackend {
        polls_before_complete: usize,
        polls: usize,
        fail_submit: bool,
        fail_poll: bool,
        submitted: bool,
    }

    impl VtdInvalidationBackend for MockBackend {
        fn submit(&mut self, _: VtdInvalidation) -> Result<(), VtdInvalidationError> {
            if self.fail_submit { return Err(VtdInvalidationError::BackendFailure); }
            self.submitted = true;
            Ok(())
        }

        fn is_complete(&mut self) -> Result<bool, VtdInvalidationError> {
            if self.fail_poll { return Err(VtdInvalidationError::BackendFailure); }
            self.polls += 1;
            Ok(self.polls > self.polls_before_complete)
        }
    }

    fn backend() -> MockBackend {
        MockBackend {
            polls_before_complete: 0, polls: 0, fail_submit: false,
            fail_poll: false, submitted: false,
        }
    }

    #[test]
    fn completes_invalidation_within_budget() {
        let mut backend = backend();
        let mut quarantine = RequesterQuarantine::<2>::new();
        assert_eq!(
            invalidate_bounded(&mut backend, &mut quarantine, REQUESTER,
                VtdInvalidation::GlobalIotlb, 2),
            Ok(()),
        );
        assert!(backend.submitted);
        assert!(quarantine.is_empty());
    }

    #[test]
    fn timeout_quarantines_requester() {
        let mut backend = backend();
        backend.polls_before_complete = 4;
        let mut quarantine = RequesterQuarantine::<2>::new();
        assert_eq!(
            invalidate_bounded(&mut backend, &mut quarantine, REQUESTER,
                VtdInvalidation::Domain { domain_id: 7 }, 2),
            Err(VtdInvalidationError::Timeout),
        );
        assert!(quarantine.contains(REQUESTER));
    }

    #[test]
    fn submit_and_status_failures_quarantine_requester() {
        for fail_submit in [true, false] {
            let mut backend = backend();
            backend.fail_submit = fail_submit;
            backend.fail_poll = !fail_submit;
            let mut quarantine = RequesterQuarantine::<2>::new();
            assert_eq!(
                invalidate_bounded(&mut backend, &mut quarantine, REQUESTER,
                    VtdInvalidation::GlobalIotlb, 2),
                Err(VtdInvalidationError::BackendFailure),
            );
            assert!(quarantine.contains(REQUESTER));
        }
    }

    #[test]
    fn refuses_zero_budget_and_invalid_page_requests() {
        let mut backend = backend();
        let mut quarantine = RequesterQuarantine::<2>::new();
        assert_eq!(
            invalidate_bounded(&mut backend, &mut quarantine, REQUESTER,
                VtdInvalidation::GlobalIotlb, 0),
            Err(VtdInvalidationError::Timeout),
        );
        assert!(quarantine.contains(REQUESTER));
        assert_eq!(
            VtdInvalidation::Page { domain_id: 1, iova: 3 }.validate(),
            Err(VtdInvalidationError::InvalidRequest),
        );
    }

    #[test]
    fn quarantine_is_deduplicated_and_capacity_is_fail_closed() {
        let second = RequesterId { device: 3, ..REQUESTER };
        let mut quarantine = RequesterQuarantine::<1>::new();
        quarantine.quarantine(REQUESTER).unwrap();
        quarantine.quarantine(REQUESTER).unwrap();
        assert_eq!(quarantine.len(), 1);
        assert_eq!(quarantine.quarantine(second),
            Err(VtdInvalidationError::QuarantineCapacity));
    }

    #[test]
    fn validates_fault_direction_and_requester() {
        let fault = VtdFault {
            requester: REQUESTER, reason: 4, read: true, write: false,
            address: 0x1234_5000,
        };
        assert_eq!(fault.validate(), Ok(fault));
        assert_eq!(
            VtdFault { read: true, write: true, ..fault }.validate(),
            Err(VtdInvalidationError::InvalidRequest),
        );
    }
}

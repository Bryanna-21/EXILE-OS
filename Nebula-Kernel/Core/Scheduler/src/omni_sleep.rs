//! Translation of Nebula sleep completion into the legacy OMNI syscall result model.
//!
//! This module is deliberately policy-free: it does not block, wake, or switch threads.
//! The caller must invoke it only after the canonical dispatcher has resumed the same
//! thread that requested sleep. Keeping translation separate makes the ABI mapping
//! testable without pretending the old OMNI scheduler is already removed.

use crate::sched::SleepOutcome;
use crate::thread::WakeReason;

/// Meaning of a completed legacy OMNI sleep request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OmniSleepResult {
    /// A zero-tick request completed without blocking.
    Immediate,
    /// The requested deadline expired.
    Timeout,
    /// An event wake-up resumed the sleeper.
    Woken,
    /// Another thread explicitly interrupted the sleep.
    Cancelled,
    /// The canonical thread has no recorded completion reason; do not guess.
    Unresolved,
}

/// Translate the canonical scheduler's completion state to the legacy OMNI ABI.
///
/// `SleepOutcome::Sleeping` is returned only after the dispatcher has switched away
/// and later resumed this thread. A missing wake reason is intentionally unresolved
/// rather than being silently treated as a timeout.
pub const fn translate_sleep_result(
    outcome: SleepOutcome,
    wake_reason: WakeReason,
) -> OmniSleepResult {
    match outcome {
        SleepOutcome::Immediate => OmniSleepResult::Immediate,
        SleepOutcome::Sleeping => match wake_reason {
            WakeReason::Timeout => OmniSleepResult::Timeout,
            WakeReason::Event => OmniSleepResult::Woken,
            WakeReason::Cancelled => OmniSleepResult::Cancelled,
            WakeReason::None => OmniSleepResult::Unresolved,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_tick_sleep_is_immediate() {
        assert_eq!(
            translate_sleep_result(SleepOutcome::Immediate, WakeReason::None),
            OmniSleepResult::Immediate
        );
    }

    #[test]
    fn deadline_expiry_maps_to_timeout() {
        assert_eq!(
            translate_sleep_result(SleepOutcome::Sleeping, WakeReason::Timeout),
            OmniSleepResult::Timeout
        );
    }

    #[test]
    fn event_wake_maps_to_woken() {
        assert_eq!(
            translate_sleep_result(SleepOutcome::Sleeping, WakeReason::Event),
            OmniSleepResult::Woken
        );
    }

    #[test]
    fn interrupted_sleep_maps_to_cancelled() {
        assert_eq!(
            translate_sleep_result(SleepOutcome::Sleeping, WakeReason::Cancelled),
            OmniSleepResult::Cancelled
        );
    }

    #[test]
    fn missing_wake_reason_is_not_misreported_as_timeout() {
        assert_eq!(
            translate_sleep_result(SleepOutcome::Sleeping, WakeReason::None),
            OmniSleepResult::Unresolved
        );
    }
}

//! Cross-CPU address-space reclamation over the existing per-CPU and TLB owners.
//!
//! D5 remains the sole process/address-space owner. This module supplies its SMP evidence:
//! no CPU may still publish the target CR3, and a full remote TLB shootdown must acknowledge
//! before D5 can release page-table or data frames.
//!
//! Activation and reclamation share one transition gate. It disables scheduling but leaves
//! interrupts enabled while waiting/holding, so a remote CPU spinning for the gate can still
//! service the TLB-shootdown IPI. The IPI handler never takes this gate.

#[cfg(all(target_arch = "x86_64", not(test)))]
use core::sync::atomic::{AtomicBool, Ordering};

#[cfg(all(target_arch = "x86_64", not(test)))]
static ADDRESS_SPACE_TRANSITION_LOCK: AtomicBool = AtomicBool::new(false);

#[cfg(all(target_arch = "x86_64", not(test)))]
#[must_use = "hold this guard until page-table and physical-frame destruction has completed"]
pub struct AddressSpaceTransitionGuard;

#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn lock_address_space_transitions() -> Result<AddressSpaceTransitionGuard, ()> {
    crate::smp::preempt::disable().map_err(|_| ())?;
    let mut local_flush = crate::smp::shootdown::HwFlush;
    let mut spins = 0u64;
    while ADDRESS_SPACE_TRANSITION_LOCK
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        // Scheduler hooks can enter with interrupts masked. Service the existing shootdown
        // state machine while waiting so an acknowledgement cannot be starved behind this gate.
        crate::smp::shootdown::SHOOTDOWN.service(&mut local_flush);
        spins += 1;
        if spins > crate::smp::shootdown::SHOOTDOWN_SPIN_LIMIT {
            crate::smp::preempt::enable().map_err(|_| ())?;
            return Err(());
        }
        core::hint::spin_loop();
    }
    Ok(AddressSpaceTransitionGuard)
}

#[cfg(all(target_arch = "x86_64", not(test)))]
impl Drop for AddressSpaceTransitionGuard {
    fn drop(&mut self) {
        ADDRESS_SPACE_TRANSITION_LOCK.store(false, Ordering::Release);
        crate::smp::preempt::enable().expect("address-space transition preemption underflow");
    }
}

#[cfg(all(target_arch = "x86_64", not(test)))]
use crate::smp::{CpuId, MAX_CPUS, cpu_local};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShootdownFailure {
    Busy,
    Timeout { missing: u64 },
    Ipi { unreachable: u64 },
    Invalid,
}

pub trait CrossCpuReclaimEvidence {
    fn inactive_on_every_cpu(&self, cr3: u64) -> bool;
    fn remote_tlb_acknowledged(&self, cr3: u64) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReclaimGateError {
    ActiveOnCpu { mask: u64 },
    Shootdown(ShootdownFailure),
    TransitionBusy,
    HardwareUnavailable,
}

/// Bit mask of online CPUs that currently publish the requested CR3 as their active address space.
#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn active_cpu_mask(cr3: u64) -> u64 {
    if cr3 == 0 {
        return 0;
    }
    let online = cpu_local::online_mask();
    let mut active = 0u64;
    for id in 0..MAX_CPUS {
        let bit = 1u64 << id;
        if online & bit == 0 {
            continue;
        }
        if cpu_local::cpu(id as CpuId).is_some_and(|slot| slot.active_cr3() == cr3) {
            active |= bit;
        }
    }
    active
}

#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn active_on_any_cpu(cr3: u64) -> bool {
    active_cpu_mask(cr3) != 0
}

#[cfg(any(test, not(target_arch = "x86_64")))]
pub fn active_on_any_cpu(_cr3: u64) -> bool {
    false
}

/// Testable fail-closed gate. A non-empty active mask prevents the shootdown and reclamation.
/// A missing acknowledgement propagates as an error, so callers must retain the address space.
pub fn gate_with<F>(
    active_mask: u64,
    online_mask: u64,
    shootdown: F,
) -> Result<(), ReclaimGateError>
where
    F: FnOnce(u64) -> Result<(), ShootdownFailure>,
{
    if active_mask != 0 {
        return Err(ReclaimGateError::ActiveOnCpu { mask: active_mask });
    }
    if online_mask == 0 {
        return Err(ReclaimGateError::HardwareUnavailable);
    }
    shootdown(online_mask).map_err(ReclaimGateError::Shootdown)
}

/// Verify no CPU is executing the address space, then invalidate all online CPUs and wait for
/// every IPI acknowledgement. A timeout or failed IPI is an explicit no-reclaim result.
#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn invalidate_before_reclaim(cr3: u64) -> Result<(), ReclaimGateError> {
    // Compatibility entry point for callers that only need the invalidation operation.
    let transition =
        lock_address_space_transitions().map_err(|_| ReclaimGateError::TransitionBusy)?;
    invalidate_before_reclaim_locked(&transition, cr3)
}

/// Perform the residency check and acknowledged shootdown while the caller holds the
/// transition guard. The caller must retain that guard until the physical frames are released.
#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn invalidate_before_reclaim_locked(
    _transition: &AddressSpaceTransitionGuard,
    cr3: u64,
) -> Result<(), ReclaimGateError> {
    if cr3 == 0 {
        return Err(ReclaimGateError::HardwareUnavailable);
    }
    let active = active_cpu_mask(cr3);
    let online = cpu_local::online_mask();
    gate_with(active, online, |targets| {
        crate::smp::shootdown::shootdown(crate::smp::shootdown::Request::All, targets).map_err(
            |error| match error {
                crate::smp::shootdown::ShootError::Busy => ShootdownFailure::Busy,
                crate::smp::shootdown::ShootError::Timeout { missing } => {
                    ShootdownFailure::Timeout { missing }
                }
                crate::smp::shootdown::ShootError::Ipi { unreachable } => {
                    ShootdownFailure::Ipi { unreachable }
                }
                crate::smp::shootdown::ShootError::Invalid => ShootdownFailure::Invalid,
            },
        )
    })
}

#[cfg(any(test, not(target_arch = "x86_64")))]
pub fn invalidate_before_reclaim(_cr3: u64) -> Result<(), ReclaimGateError> {
    Err(ReclaimGateError::HardwareUnavailable)
}

/// Compatibility predicate retained for existing K4 policy callers. Runtime reclamation uses
/// invalidate_before_reclaim, not this boolean-only helper.
pub fn may_reclaim<E: CrossCpuReclaimEvidence>(evidence: &E, cr3: u64) -> bool {
    evidence.inactive_on_every_cpu(cr3) && evidence.remote_tlb_acknowledged(cr3)
}

pub const REQUIRES_REMOTE_TLB_ACK: bool = true;
pub const REQUIRES_ALL_CPU_INACTIVITY: bool = true;

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    struct Evidence {
        inactive: bool,
        acknowledged: bool,
    }

    impl CrossCpuReclaimEvidence for Evidence {
        fn inactive_on_every_cpu(&self, _: u64) -> bool {
            self.inactive
        }

        fn remote_tlb_acknowledged(&self, _: u64) -> bool {
            self.acknowledged
        }
    }

    #[test]
    fn reclamation_requires_inactivity_and_remote_acknowledgement() {
        assert!(!may_reclaim(
            &Evidence {
                inactive: false,
                acknowledged: false
            },
            0x4000
        ));
        assert!(!may_reclaim(
            &Evidence {
                inactive: true,
                acknowledged: false
            },
            0x4000
        ));
        assert!(!may_reclaim(
            &Evidence {
                inactive: false,
                acknowledged: true
            },
            0x4000
        ));
        assert!(may_reclaim(
            &Evidence {
                inactive: true,
                acknowledged: true
            },
            0x4000
        ));
        assert!(REQUIRES_REMOTE_TLB_ACK && REQUIRES_ALL_CPU_INACTIVITY);
    }

    #[test]
    fn active_remote_cpu_prevents_shootdown_and_reclamation() {
        let called = Cell::new(false);
        let result = gate_with(0b0100, 0b1111, |_| {
            called.set(true);
            Ok(())
        });
        assert_eq!(result, Err(ReclaimGateError::ActiveOnCpu { mask: 0b0100 }));
        assert!(!called.get());
    }

    #[test]
    fn missing_remote_ack_is_a_no_reclaim_error() {
        let result = gate_with(0, 0b1011, |_| {
            Err(ShootdownFailure::Timeout { missing: 0b1000 })
        });
        assert_eq!(
            result,
            Err(ReclaimGateError::Shootdown(ShootdownFailure::Timeout {
                missing: 0b1000
            }))
        );
    }

    #[test]
    fn successful_gate_targets_every_online_cpu() {
        let seen = Cell::new(0);
        let result = gate_with(0, 0b1011, |targets| {
            seen.set(targets);
            Ok(())
        });
        assert_eq!(result, Ok(()));
        assert_eq!(seen.get(), 0b1011);
    }

    #[test]
    fn empty_online_set_fails_closed() {
        let called = Cell::new(false);
        let result = gate_with(0, 0, |_| {
            called.set(true);
            Ok(())
        });
        assert_eq!(result, Err(ReclaimGateError::HardwareUnavailable));
        assert!(!called.get());
    }
}

#![no_std]
//! K5 fail-closed recovery policy primitives.
//! Side-effect free: platform code must supply authenticated evidence and durable storage.

#[cfg(test)]
extern crate std;

pub mod boot_auth;
pub mod crash_storage;
pub mod key_policy;
pub mod recovery_runtime;
pub mod rollback_guard;
pub mod update_transaction;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum FailureKind {
    KernelPanic = 1,
    Watchdog = 2,
    BootValidation = 3,
    UserTaskFault = 4,
    HardwareFault = 5,
    Unknown = 255,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum RecoveryAction {
    Continue = 0,
    IsolateTask = 1,
    RetryBoot = 2,
    RecoveryEnvironment = 3,
    Halt = 4,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum BootStage {
    Reset = 0,
    EarlyValidation = 1,
    MemoryReady = 2,
    RuntimeReady = 3,
    Shutdown = 4,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct CrashRecord {
    pub sequence: u64,
    pub stage: BootStage,
    pub failure: FailureKind,
    pub cpu_id: u32,
    pub code: u32,
}

impl CrashRecord {
    pub const EMPTY: Self = Self {
        sequence: 0,
        stage: BootStage::Reset,
        failure: FailureKind::Unknown,
        cpu_id: 0,
        code: 0,
    };

    pub const fn new(
        sequence: u64,
        stage: BootStage,
        failure: FailureKind,
        cpu_id: u32,
        code: u32,
    ) -> Self {
        Self {
            sequence,
            stage,
            failure,
            cpu_id,
            code,
        }
    }
}

pub struct CrashJournal<const N: usize> {
    records: [Option<CrashRecord>; N],
    next: usize,
    len: usize,
}

impl<const N: usize> CrashJournal<N> {
    pub const fn new() -> Self {
        Self {
            records: [None; N],
            next: 0,
            len: 0,
        }
    }

    pub fn push(&mut self, record: CrashRecord) -> Result<(), JournalError> {
        if N == 0 {
            return Err(JournalError::ZeroCapacity);
        }
        self.records[self.next] = Some(record);
        self.next = (self.next + 1) % N;
        self.len = core::cmp::min(self.len + 1, N);
        Ok(())
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the newest record first; age zero is the most recent record.
    pub fn newest(&self, age: usize) -> Option<CrashRecord> {
        if age >= self.len || N == 0 {
            return None;
        }
        self.records[(self.next + N - 1 - age) % N]
    }
}

impl<const N: usize> Default for CrashJournal<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JournalError {
    ZeroCapacity,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoveryPolicy {
    pub max_boot_retries: u8,
}

impl RecoveryPolicy {
    pub const FAIL_CLOSED: Self = Self {
        max_boot_retries: 1,
    };

    pub const fn new(max_boot_retries: u8) -> Self {
        Self { max_boot_retries }
    }

    pub const fn decide(
        &self,
        failure: FailureKind,
        retries_used: u8,
        boot_chain_authenticated: bool,
        rollback_floor_valid: bool,
        recovery_image_valid: bool,
    ) -> RecoveryAction {
        if !boot_chain_authenticated || !rollback_floor_valid {
            return RecoveryAction::Halt;
        }

        match failure {
            FailureKind::UserTaskFault => RecoveryAction::IsolateTask,
            FailureKind::KernelPanic | FailureKind::Watchdog => {
                if retries_used < self.max_boot_retries {
                    RecoveryAction::RetryBoot
                } else if recovery_image_valid {
                    RecoveryAction::RecoveryEnvironment
                } else {
                    RecoveryAction::Halt
                }
            }
            FailureKind::BootValidation | FailureKind::HardwareFault | FailureKind::Unknown => {
                if recovery_image_valid {
                    RecoveryAction::RecoveryEnvironment
                } else {
                    RecoveryAction::Halt
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReleaseEvidence {
    pub k3_process_runtime: bool,
    pub k3_abi_runtime: bool,
    pub k4_smp_runtime: bool,
    pub k4_device_runtime: bool,
    pub boot_signature_verified: bool,
    pub anti_rollback_enforced: bool,
    pub reproducible_artifact_verified: bool,
    pub qemu_regression_complete: bool,
    pub security_review_complete: bool,
    pub hardware_acceptance_complete: bool,
}

impl ReleaseEvidence {
    pub const fn denied() -> Self {
        Self {
            k3_process_runtime: false,
            k3_abi_runtime: false,
            k4_smp_runtime: false,
            k4_device_runtime: false,
            boot_signature_verified: false,
            anti_rollback_enforced: false,
            reproducible_artifact_verified: false,
            qemu_regression_complete: false,
            security_review_complete: false,
            hardware_acceptance_complete: false,
        }
    }

    pub const fn authorizes_release(&self) -> bool {
        self.k3_process_runtime
            && self.k3_abi_runtime
            && self.k4_smp_runtime
            && self.k4_device_runtime
            && self.boot_signature_verified
            && self.anti_rollback_enforced
            && self.reproducible_artifact_verified
            && self.qemu_regression_complete
            && self.security_review_complete
            && self.hardware_acceptance_complete
    }
}

/// Durable monotonic version storage contract.
///
/// A platform implementation must make `compare_and_advance` atomic across reset/power loss:
/// it may return success only after the new floor is durable, and it must reject a stale
/// `expected` value without changing the floor. A TPM NV counter or authenticated,
/// rollback-resistant firmware variable may implement this contract; ordinary RAM or an
/// unprotected filesystem does not.
///
/// The caller MUST first complete image signature and digest verification. This function only
/// enforces version monotonicity; it is not an image authenticator and must never be called on
/// untrusted metadata.
pub trait MonotonicFloorStore {
    fn read_floor(&self) -> Result<u64, FloorStoreError>;
    fn compare_and_advance(&mut self, expected: u64, next: u64) -> Result<(), FloorStoreError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FloorStoreError {
    Unavailable,
    Conflict,
    Corrupt,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AntiRollbackError {
    InvalidVersion,
    RollbackDetected { floor: u64, image: u64 },
    StoreUnavailable,
    ConcurrentUpdate,
    UnconfirmedCommit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FloorReceipt {
    pub previous_floor: u64,
    pub accepted_floor: u64,
    pub advanced: bool,
}

/// Accept an already-authenticated image version and durably advance the rollback floor.
///
/// Equality is allowed so the currently installed image can reboot. Older versions are
/// rejected. A newer version is accepted only after an atomic durable compare-and-advance and
/// read-back. Any storage ambiguity is an error; callers must halt/recover rather than boot on
/// an unconfirmed floor. This routine deliberately does not provide a RAM-backed production
/// implementation.
pub fn enforce_monotonic_version<S: MonotonicFloorStore>(
    store: &mut S,
    image_version: u64,
) -> Result<FloorReceipt, AntiRollbackError> {
    if image_version == 0 {
        return Err(AntiRollbackError::InvalidVersion);
    }
    let floor = store
        .read_floor()
        .map_err(|_| AntiRollbackError::StoreUnavailable)?;
    if image_version < floor {
        return Err(AntiRollbackError::RollbackDetected {
            floor,
            image: image_version,
        });
    }
    if image_version == floor {
        return Ok(FloorReceipt {
            previous_floor: floor,
            accepted_floor: floor,
            advanced: false,
        });
    }

    store
        .compare_and_advance(floor, image_version)
        .map_err(|error| match error {
            FloorStoreError::Conflict => AntiRollbackError::ConcurrentUpdate,
            FloorStoreError::Unavailable | FloorStoreError::Corrupt => {
                AntiRollbackError::StoreUnavailable
            }
        })?;

    let committed = store
        .read_floor()
        .map_err(|_| AntiRollbackError::StoreUnavailable)?;
    if committed < image_version {
        return Err(AntiRollbackError::UnconfirmedCommit);
    }
    if committed > image_version {
        return Err(AntiRollbackError::RollbackDetected {
            floor: committed,
            image: image_version,
        });
    }
    Ok(FloorReceipt {
        previous_floor: floor,
        accepted_floor: committed,
        advanced: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MemoryFloor {
        floor: u64,
        fail_read: bool,
        fail_after_write: bool,
        reads: core::cell::Cell<u8>,
        conflict: bool,
    }

    impl MonotonicFloorStore for MemoryFloor {
        fn read_floor(&self) -> Result<u64, FloorStoreError> {
            let read_number = self.reads.get();
            self.reads.set(read_number.saturating_add(1));
            if self.fail_read || (self.fail_after_write && read_number >= 1) {
                Err(FloorStoreError::Unavailable)
            } else {
                Ok(self.floor)
            }
        }

        fn compare_and_advance(&mut self, expected: u64, next: u64) -> Result<(), FloorStoreError> {
            if self.conflict || self.floor != expected || next <= expected {
                return Err(FloorStoreError::Conflict);
            }
            self.floor = next;
            Ok(())
        }
    }

    #[test]
    fn anti_rollback_rejects_zero_and_older_versions_without_mutation() {
        let mut store = MemoryFloor {
            floor: 7,
            fail_read: false,
            fail_after_write: false,
            reads: core::cell::Cell::new(0),
            conflict: false,
        };
        assert_eq!(
            enforce_monotonic_version(&mut store, 0),
            Err(AntiRollbackError::InvalidVersion)
        );
        assert_eq!(
            enforce_monotonic_version(&mut store, 6),
            Err(AntiRollbackError::RollbackDetected { floor: 7, image: 6 })
        );
        assert_eq!(store.floor, 7);
    }

    #[test]
    fn anti_rollback_allows_current_version_without_writing() {
        let mut store = MemoryFloor {
            floor: 7,
            fail_read: false,
            fail_after_write: false,
            reads: core::cell::Cell::new(0),
            conflict: false,
        };
        let receipt = enforce_monotonic_version(&mut store, 7).unwrap();
        assert_eq!(
            receipt,
            FloorReceipt {
                previous_floor: 7,
                accepted_floor: 7,
                advanced: false,
            }
        );
        assert_eq!(store.floor, 7);
    }

    #[test]
    fn anti_rollback_advances_only_after_durable_compare_and_advance() {
        let mut store = MemoryFloor {
            floor: 7,
            fail_read: false,
            fail_after_write: false,
            reads: core::cell::Cell::new(0),
            conflict: false,
        };
        let receipt = enforce_monotonic_version(&mut store, 9).unwrap();
        assert_eq!(
            receipt,
            FloorReceipt {
                previous_floor: 7,
                accepted_floor: 9,
                advanced: true,
            }
        );
        assert_eq!(store.floor, 9);
    }

    #[test]
    fn anti_rollback_fails_closed_on_store_error_or_race() {
        let mut unavailable = MemoryFloor {
            floor: 7,
            fail_read: true,
            fail_after_write: false,
            reads: core::cell::Cell::new(0),
            conflict: false,
        };
        assert_eq!(
            enforce_monotonic_version(&mut unavailable, 8),
            Err(AntiRollbackError::StoreUnavailable)
        );

        let mut raced = MemoryFloor {
            floor: 7,
            fail_read: false,
            fail_after_write: false,
            reads: core::cell::Cell::new(0),
            conflict: true,
        };
        assert_eq!(
            enforce_monotonic_version(&mut raced, 8),
            Err(AntiRollbackError::ConcurrentUpdate)
        );
        assert_eq!(raced.floor, 7);
    }

    #[test]
    fn anti_rollback_rejects_unconfirmed_readback() {
        let mut store = MemoryFloor {
            floor: 7,
            fail_read: false,
            fail_after_write: true,
            reads: core::cell::Cell::new(0),
            conflict: false,
        };
        assert_eq!(
            enforce_monotonic_version(&mut store, 8),
            Err(AntiRollbackError::StoreUnavailable)
        );
        // The write may have become durable even though read-back failed. The caller must
        // halt/recover; retrying the same version is safe once storage is available again.
        assert_eq!(store.floor, 8);
    }

    #[test]
    fn journal_is_bounded_and_newest_first() {
        let mut j = CrashJournal::<2>::new();
        assert!(j.is_empty());
        j.push(CrashRecord::new(
            1,
            BootStage::RuntimeReady,
            FailureKind::KernelPanic,
            0,
            7,
        ))
        .unwrap();
        j.push(CrashRecord::new(
            2,
            BootStage::MemoryReady,
            FailureKind::Watchdog,
            1,
            8,
        ))
        .unwrap();
        j.push(CrashRecord::new(
            3,
            BootStage::Reset,
            FailureKind::Unknown,
            0,
            9,
        ))
        .unwrap();
        assert_eq!(j.len(), 2);
        assert_eq!(j.newest(0).unwrap().sequence, 3);
        assert_eq!(j.newest(1).unwrap().sequence, 2);
        assert!(j.newest(2).is_none());
    }

    #[test]
    fn zero_capacity_journal_fails_closed() {
        let mut j = CrashJournal::<0>::new();
        assert_eq!(j.push(CrashRecord::EMPTY), Err(JournalError::ZeroCapacity));
        assert!(j.newest(0).is_none());
    }

    #[test]
    fn unauthenticated_or_rollback_invalid_boot_never_retries() {
        let p = RecoveryPolicy::FAIL_CLOSED;
        assert_eq!(
            p.decide(FailureKind::KernelPanic, 0, false, true, true),
            RecoveryAction::Halt
        );
        assert_eq!(
            p.decide(FailureKind::KernelPanic, 0, true, false, true),
            RecoveryAction::Halt
        );
    }

    #[test]
    fn retry_is_bounded_and_recovery_requires_valid_image() {
        let p = RecoveryPolicy::new(1);
        assert_eq!(
            p.decide(FailureKind::Watchdog, 0, true, true, true),
            RecoveryAction::RetryBoot
        );
        assert_eq!(
            p.decide(FailureKind::Watchdog, 1, true, true, true),
            RecoveryAction::RecoveryEnvironment
        );
        assert_eq!(
            p.decide(FailureKind::Watchdog, 1, true, true, false),
            RecoveryAction::Halt
        );
    }

    #[test]
    fn user_task_fault_is_isolated() {
        assert_eq!(
            RecoveryPolicy::FAIL_CLOSED.decide(FailureKind::UserTaskFault, 0, true, true, false),
            RecoveryAction::IsolateTask
        );
    }

    #[test]
    fn validation_and_hardware_failures_require_recovery_image() {
        let p = RecoveryPolicy::FAIL_CLOSED;
        assert_eq!(
            p.decide(FailureKind::BootValidation, 0, true, true, false),
            RecoveryAction::Halt
        );
        assert_eq!(
            p.decide(FailureKind::HardwareFault, 0, true, true, true),
            RecoveryAction::RecoveryEnvironment
        );
    }

    #[test]
    fn release_gate_requires_every_acceptance_bit() {
        let mut e = ReleaseEvidence::denied();
        assert!(!e.authorizes_release());
        e.k3_process_runtime = true;
        e.k3_abi_runtime = true;
        e.k4_smp_runtime = true;
        e.k4_device_runtime = true;
        e.boot_signature_verified = true;
        e.anti_rollback_enforced = true;
        e.reproducible_artifact_verified = true;
        e.qemu_regression_complete = true;
        e.security_review_complete = true;
        assert!(!e.authorizes_release());
        e.hardware_acceptance_complete = true;
        assert!(e.authorizes_release());
    }
}

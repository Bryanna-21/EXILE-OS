//! Fail-closed recovery decision adapter requiring authenticated boot and durable crash storage.
use super::boot_auth::AuthenticatedImage;
use super::crash_storage::{CrashStorageError, DurableCrashStorage};
use super::rollback_guard::admit_authenticated_image;
use super::{BootStage, CrashRecord, FailureKind, RecoveryAction, RecoveryPolicy};
use super::MonotonicFloorStore;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryRuntimeError {
    Rollback(super::AntiRollbackError),
    CrashStorage(CrashStorageError),
}

pub struct AcceptedBoot {
    version: u64,
    key: super::boot_auth::KeyId,
}

impl AcceptedBoot {
    pub const fn version(&self) -> u64 {
        self.version
    }

    pub const fn key_id(&self) -> super::boot_auth::KeyId {
        self.key
    }
}

/// Authenticates the provenance of the image receipt against the durable rollback floor.
pub fn accept_boot<S: MonotonicFloorStore>(
    store: &mut S,
    image: &AuthenticatedImage,
) -> Result<AcceptedBoot, RecoveryRuntimeError> {
    admit_authenticated_image(store, image).map_err(RecoveryRuntimeError::Rollback)?;
    Ok(AcceptedBoot {
        version: image.version(),
        key: image.key_id(),
    })
}

/// Persist failure evidence before selecting a recovery action. If durable storage is unavailable,
/// halt; a recovery decision without a durable record is not accepted as a recovery transition.
pub fn record_and_decide<C: DurableCrashStorage>(
    storage: &mut C,
    policy: RecoveryPolicy,
    boot: &AcceptedBoot,
    sequence: u64,
    stage: BootStage,
    failure: FailureKind,
    cpu: u32,
    code: u32,
    retries_used: u8,
    recovery_image_valid: bool,
) -> Result<RecoveryAction, RecoveryRuntimeError> {
    let record = CrashRecord::new(sequence, stage, failure, cpu, code);
    storage
        .append_durable(record)
        .map_err(RecoveryRuntimeError::CrashStorage)?;
    let latest = storage
        .newest(0)
        .map_err(RecoveryRuntimeError::CrashStorage)?
        .ok_or(RecoveryRuntimeError::CrashStorage(
            CrashStorageError::Corrupt,
        ))?;
    if latest != record {
        return Err(RecoveryRuntimeError::CrashStorage(
            CrashStorageError::Corrupt,
        ));
    }
    let _accepted_version = boot.version;
    Ok(policy.decide(failure, retries_used, true, true, recovery_image_valid))
}

#[cfg(test)]
mod tests {
    use super::super::crash_storage::DURABLE_BACKEND_IMPLEMENTED;

    #[test]
    fn durable_backend_remains_an_explicit_platform_prerequisite() {
        assert!(!DURABLE_BACKEND_IMPLEMENTED);
    }
}

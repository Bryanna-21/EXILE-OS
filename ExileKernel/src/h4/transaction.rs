use super::{error::H4Error, types::TransactionId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionStage {
    HandedOff,
    Registering,
    RegistrationPending,
    Registered,
    Reclaiming,
    RecoveryPending,
    Complete,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub resources: usize,
    pub registered: usize,
    pub reclaimed: usize,
    pub failed_index: Option<usize>,
}
pub struct TeardownTransaction {
    pub id: TransactionId,
    pub stage: TransactionStage,
    pub progress: Progress,
}
impl TeardownTransaction {
    pub const fn new(id: TransactionId, resources: usize) -> Self {
        Self {
            id,
            stage: TransactionStage::HandedOff,
            progress: Progress {
                resources,
                registered: 0,
                reclaimed: 0,
                failed_index: None,
            },
        }
    }
    pub fn registration_started(&mut self) -> Result<(), H4Error> {
        if !matches!(
            self.stage,
            TransactionStage::HandedOff | TransactionStage::RegistrationPending
        ) {
            return Err(H4Error::InvalidTransition);
        }
        self.stage = TransactionStage::Registering;
        Ok(())
    }
    pub fn registration_succeeded(&mut self) {
        self.progress.registered = self.progress.registered.saturating_add(1);
    }
    pub fn registration_failed(&mut self, index: usize) {
        self.progress.failed_index = Some(index);
        self.stage = TransactionStage::RegistrationPending;
    }
    pub fn registration_complete(&mut self) -> Result<(), H4Error> {
        if self.progress.registered != self.progress.resources {
            return Err(H4Error::RegistrationPending);
        }
        self.stage = TransactionStage::Registered;
        self.progress.failed_index = None;
        Ok(())
    }
    pub fn reclaim_started(&mut self) -> Result<(), H4Error> {
        if self.stage != TransactionStage::Registered {
            return Err(H4Error::InvalidTransition);
        }
        self.stage = TransactionStage::Reclaiming;
        Ok(())
    }
    pub fn reclaim_succeeded(&mut self) {
        self.progress.reclaimed = self.progress.reclaimed.saturating_add(1);
    }
    pub fn reclaim_failed(&mut self, index: usize) {
        self.progress.failed_index = Some(index);
        self.stage = TransactionStage::RecoveryPending;
    }
    pub fn reclaim_complete(&mut self) -> Result<(), H4Error> {
        if self.progress.reclaimed != self.progress.resources {
            return Err(H4Error::RecoveryPending);
        }
        self.stage = TransactionStage::Complete;
        self.progress.failed_index = None;
        Ok(())
    }
}

use super::{
    error::H4Error,
    lifecycle::Lifecycle,
    registry::Registry,
    statistics::H4Statistics,
    transaction::{TeardownTransaction, TransactionStage},
    types::{ResourceId, ResourceIdentity, ResourceKind, TransactionId},
};
use crate::{
    h2::{FrameOwner, H2FrameHandle},
    h3::{AllocationId, H3Error, Priority, Reclaimer},
};

pub struct H4BuildFailure<Handoff> {
    pub error: H4Error,
    pub handoff: Handoff,
}

pub struct H4Session<'m, 'a, const R: usize, const A: usize, const N: usize, const S: usize> {
    pub(crate) reclaimer: Reclaimer<'m, 'a, R, A, N>,
    pub(crate) registry: Registry<S>,
    pub(crate) handles: [Option<H2FrameHandle>; S],
    pub(crate) source_generations: [Option<u32>; S],
    pub(crate) h3_ids: [Option<AllocationId>; S],
    pub(crate) h4_ids: [Option<ResourceId>; S],
    pub(crate) owner: FrameOwner,
    pub(crate) transaction: TeardownTransaction,
    pub(crate) statistics: H4Statistics,
}
impl<'m, 'a, const R: usize, const A: usize, const N: usize, const S: usize>
    H4Session<'m, 'a, R, A, N, S>
{
    pub(crate) fn from_parts(
        reclaimer: Reclaimer<'m, 'a, R, A, N>,
        owner: FrameOwner,
        handles: [Option<H2FrameHandle>; S],
        source_generations: [Option<u32>; S],
        len: usize,
    ) -> Self {
        Self {
            reclaimer,
            registry: Registry::new(),
            handles,
            source_generations,
            h3_ids: [None; S],
            h4_ids: [None; S],
            owner,
            transaction: TeardownTransaction::new(TransactionId(1), len),
            statistics: H4Statistics {
                resources_handed_off: len,
                ..H4Statistics::default()
            },
        }
    }
    pub fn register_pending(&mut self) -> Result<(), H4Error> {
        if self.transaction.stage == TransactionStage::Registered
            || self.transaction.stage == TransactionStage::Reclaiming
            || self.transaction.stage == TransactionStage::Complete
        {
            return Ok(());
        }
        self.transaction.registration_started()?;
        for i in 0..S {
            if self.handles[i].is_none() {
                continue;
            }
            let handle = self.handles[i].take().ok_or(H4Error::InvalidIdentity)?;
            let mut identity = ResourceIdentity::from_handle(&handle);
            let Some(source_generation) = self.source_generations[i] else {
                self.handles[i] = Some(handle);
                self.transaction.registration_failed(i);
                return Err(H4Error::InvalidIdentity);
            };
            identity.source = Some(super::types::SourceLeaseIdentity {
                slot: i,
                generation: source_generation,
            });
            let h4id = match self.h4_ids[i] {
                Some(id) => id,
                None => match self.registry.insert(
                    identity,
                    self.owner,
                    ResourceKind::E3PageTable,
                    Lifecycle::RegistrationPending,
                    1,
                    0,
                ) {
                    Ok(id) => {
                        self.h4_ids[i] = Some(id);
                        id
                    }
                    Err(error) => {
                        self.handles[i] = Some(handle);
                        self.transaction.registration_failed(i);
                        return Err(error);
                    }
                },
            };
            match self
                .reclaimer
                .register(handle, self.owner, Priority::Normal, true)
            {
                Ok(id) => {
                    self.h3_ids[i] = Some(id);
                    self.registry.transition(h4id, Lifecycle::Registered)?;
                    self.transaction.registration_succeeded();
                    self.statistics.resources_registered =
                        self.statistics.resources_registered.saturating_add(1);
                }
                Err(failure) => {
                    self.handles[i] = Some(failure.handle);
                    self.transaction.registration_failed(i);
                    self.statistics.registration_failures =
                        self.statistics.registration_failures.saturating_add(1);
                    return Err(H4Error::H3(failure.error));
                }
            }
        }
        self.transaction.registration_complete()?;
        Ok(())
    }
    pub fn reclaim_all(&mut self) -> Result<(), H4Error> {
        if self.transaction.stage == TransactionStage::Complete {
            return Ok(());
        }
        if self.transaction.stage == TransactionStage::RecoveryPending {
            return Err(H4Error::RecoveryPending);
        }
        if self.handles.iter().any(Option::is_some) {
            return Err(H4Error::RegistrationPending);
        }
        self.transaction.reclaim_started()?;
        for i in 0..S {
            let Some(id) = self.h3_ids[i] else {
                continue;
            };
            let h4id = self.h4_ids[i].ok_or(H4Error::RegistryCorrupt)?;
            if self.registry.get(h4id)?.lifecycle == Lifecycle::Reclaimed {
                continue;
            }
            self.registry.transition(h4id, Lifecycle::ReclaimPending)?;
            match self.reclaimer.reclaim(id) {
                Ok(_) => {
                    self.registry.transition(h4id, Lifecycle::Reclaimed)?;
                    self.transaction.reclaim_succeeded();
                    self.statistics.leases_relinquished =
                        self.statistics.leases_relinquished.saturating_add(1);
                }
                Err(error) => {
                    self.registry.transition(h4id, Lifecycle::RecoveryPending)?;
                    self.transaction.reclaim_failed(i);
                    self.statistics.reclaim_failures =
                        self.statistics.reclaim_failures.saturating_add(1);
                    return Err(H4Error::H3(error));
                }
            }
        }
        self.transaction.reclaim_complete()?;
        Ok(())
    }
    pub fn audit(&self) -> Result<(), H4Error> {
        super::audit::audit(&self.registry, &self.transaction)?;
        self.reclaimer.audit().map_err(H4Error::H3)
    }
    pub const fn statistics(&self) -> H4Statistics {
        self.statistics
    }
    pub const fn progress(&self) -> super::transaction::Progress {
        self.transaction.progress
    }
    pub const fn owner(&self) -> FrameOwner {
        self.owner
    }
    pub fn resource_snapshot(
        &self,
        index: usize,
    ) -> Result<super::types::ResourceSnapshot, H4Error> {
        let id = self
            .h4_ids
            .get(index)
            .and_then(|x| *x)
            .ok_or(H4Error::StaleGeneration)?;
        self.registry.snapshot(id)
    }
    pub fn h3_statistics(&self) -> crate::h3::statistics::H3Statistics {
        self.reclaimer.statistics()
    }
    pub fn h3_error_is_recoverable(error: H3Error) -> bool {
        matches!(error, H3Error::H2(_) | H3Error::RetryLimit)
    }
}

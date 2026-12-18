use super::{
    audit::{self, AuditReport},
    error::{J1Error, Result},
    g3_adapter::G3VectorPool,
    generation::{InterruptId, SlotGeneration},
    handle::{InterruptHandle, RecoveryTicket},
    identity::{DeviceAuthority, HolderId},
    lifecycle::ReservationState,
    planner,
    record::InterruptRecord,
    recovery::RecoveryReport,
    release,
    request::InterruptRequest,
    statistics::{Statistics, bump},
    transaction,
    vector_set::VectorSet,
};
use crate::e2::device_id::DeviceId;
#[derive(Debug, Clone, Copy)]
pub(super) struct Slot {
    pub(super) generation: SlotGeneration,
    pub(super) record: Option<InterruptRecord>,
}
impl Slot {
    pub const fn new() -> Self {
        Self {
            generation: SlotGeneration::new(),
            record: None,
        }
    }
}

pub struct InterruptRegistry<const N: usize, const V: usize> {
    tag: u32,
    pub(super) slots: [Slot; N],
    pub(super) pool: G3VectorPool<V>,
    stats: Statistics,
}
impl<const N: usize, const V: usize> InterruptRegistry<N, V> {
    pub fn new(tag: u32) -> Result<Self> {
        if tag == 0 {
            return Err(J1Error::InvalidRegistryTag);
        }
        Ok(Self {
            tag,
            slots: [Slot::new(); N],
            pool: G3VectorPool::new(),
            stats: Statistics::default(),
        })
    }
    pub const fn capacity(&self) -> usize {
        N
    }
    pub fn live(&self) -> usize {
        self.slots.iter().filter(|s| s.record.is_some()).count()
    }
    pub fn vector_count(&self) -> usize {
        self.pool.len()
    }
    pub const fn statistics(&self) -> Statistics {
        self.stats
    }

    pub fn reserve<D: DeviceAuthority>(
        &mut self,
        request: InterruptRequest,
        devices: &D,
    ) -> Result<InterruptHandle> {
        bump(&mut self.stats.allocation_attempts);
        let plan = planner::validate(request)?;
        if !devices.is_registered(request.device) {
            bump(&mut self.stats.allocation_failures);
            return Err(J1Error::UnknownDevice);
        }
        let index = self
            .slots
            .iter()
            .position(|s| s.record.is_none() && !s.generation.is_retired())
            .ok_or(J1Error::RegistryFull)?;
        let slot_id = u16::try_from(index).map_err(|_| J1Error::RegistryFull)?;
        let id = InterruptId::new(slot_id, self.slots[index].generation.current());
        let mut record = InterruptRecord {
            id,
            device: request.device,
            holder: request.holder,
            mode: plan.mode,
            requested: plan.vectors,
            state: ReservationState::Allocating,
            vectors: VectorSet::new(),
            handler_bound: false,
        };
        self.slots[index].record = Some(record);
        if let Err(error) = transaction::allocate(
            &mut self.pool,
            request.holder.get(),
            plan.vectors,
            &mut record.vectors,
        ) {
            if release::release_vectors(&mut self.pool, &mut record.vectors).is_ok() {
                self.retire_slot(index);
                bump(&mut self.stats.allocation_failures);
                return Err(error);
            }
            record.state = ReservationState::RecoveryPending;
            self.slots[index].record = Some(record);
            bump(&mut self.stats.allocation_failures);
            return Err(J1Error::RecoveryRequired);
        }
        record.state = ReservationState::Active;
        self.slots[index].record = Some(record);
        bump(&mut self.stats.allocation_successes);
        self.stats.high_water = self.stats.high_water.max(self.live() as u64);
        Ok(InterruptHandle {
            tag: self.tag,
            id,
            device: request.device,
            holder: request.holder,
        })
    }

    fn locate(&self, handle: &InterruptHandle) -> Result<usize> {
        if handle.tag != self.tag {
            return Err(J1Error::ForeignHandle);
        }
        let index = usize::from(handle.id.slot());
        let slot = self.slots.get(index).ok_or(J1Error::StaleHandle)?;
        if !slot.generation.matches(handle.id.generation()) {
            return Err(J1Error::StaleHandle);
        }
        let record = slot.record.ok_or(J1Error::StaleHandle)?;
        if record.id != handle.id
            || record.device != handle.device
            || record.holder != handle.holder
        {
            return Err(J1Error::StaleHandle);
        }
        Ok(index)
    }
    fn locate_ticket(&self, ticket: RecoveryTicket) -> Result<usize> {
        if ticket.tag != self.tag {
            return Err(J1Error::ForeignHandle);
        }
        let index = usize::from(ticket.id.slot());
        let slot = self.slots.get(index).ok_or(J1Error::StaleHandle)?;
        if !slot.generation.matches(ticket.id.generation())
            || !slot.record.is_some_and(|r| r.id == ticket.id)
        {
            return Err(J1Error::StaleHandle);
        }
        Ok(index)
    }
    pub(crate) fn claim_handler_binding<D: super::identity::DeviceAuthority>(
        &mut self,
        handle: &InterruptHandle,
        devices: &D,
    ) -> Result<super::snapshot::InterruptLeaseSnapshot> {
        let index = self.locate(handle)?;
        if !devices.is_registered(handle.device()) {
            return Err(J1Error::UnknownDevice);
        }
        let record = self.slots[index]
            .record
            .as_mut()
            .ok_or(J1Error::StaleHandle)?;
        if record.state != ReservationState::Active {
            return Err(J1Error::InvalidState);
        }
        if record.handler_bound {
            return Err(J1Error::HandlerBound);
        }
        record.handler_bound = true;
        Ok(super::snapshot::InterruptLeaseSnapshot::from_record(
            *record, self.tag,
        ))
    }
    pub(crate) fn release_handler_binding(&mut self, handle: &InterruptHandle) -> Result<()> {
        let index = self.locate(handle)?;
        let record = self.slots[index]
            .record
            .as_mut()
            .ok_or(J1Error::StaleHandle)?;
        if !record.handler_bound {
            return Err(J1Error::InvalidState);
        }
        record.handler_bound = false;
        Ok(())
    }
    pub fn begin_release(
        &mut self,
        handle: &InterruptHandle,
        caller: HolderId,
    ) -> Result<RecoveryTicket> {
        let index = self.locate(handle)?;
        let record = self.slots[index]
            .record
            .as_mut()
            .ok_or(J1Error::StaleHandle)?;
        if caller != record.holder {
            return Err(J1Error::WrongHolder);
        }
        if record.handler_bound {
            return Err(J1Error::HandlerBound);
        }
        match record.state {
            ReservationState::Active
            | ReservationState::ReleasePending
            | ReservationState::RecoveryPending => {
                record.state = ReservationState::ReleasePending;
            }
            ReservationState::Allocating => return Err(J1Error::InvalidState),
        }
        Ok(RecoveryTicket {
            tag: self.tag,
            id: handle.id,
        })
    }
    pub fn complete_release(&mut self, ticket: RecoveryTicket) -> Result<()> {
        let index = self.locate_ticket(ticket)?;
        let mut record = self.slots[index].record.ok_or(J1Error::StaleHandle)?;
        if !record.state.is_pending() {
            return Err(J1Error::InvalidState);
        }
        match release::release_vectors(&mut self.pool, &mut record.vectors) {
            Ok(()) => {
                self.retire_slot(index);
                bump(&mut self.stats.release_successes);
                Ok(())
            }
            Err(_) => {
                record.state = ReservationState::RecoveryPending;
                self.slots[index].record = Some(record);
                bump(&mut self.stats.release_failures);
                Err(J1Error::RecoveryRequired)
            }
        }
    }
    pub fn release(&mut self, handle: &InterruptHandle, caller: HolderId) -> Result<()> {
        let ticket = self.begin_release(handle, caller)?;
        self.complete_release(ticket)
    }
    pub fn recover_pending(&mut self) -> RecoveryReport {
        let mut report = RecoveryReport::default();
        for index in 0..N {
            let Some(record) = self.slots[index].record else {
                continue;
            };
            if !record.state.is_pending() {
                continue;
            }
            report.attempted += 1;
            let ticket = RecoveryTicket {
                tag: self.tag,
                id: record.id,
            };
            match self.complete_release(ticket) {
                Ok(()) => {
                    report.recovered += 1;
                    bump(&mut self.stats.recovery_successes);
                }
                Err(_) => report.remaining += 1,
            }
        }
        report
    }
    /// Includes pending records: device removal must wait for all obligations to clear.
    pub fn active_for_device(&self, device: DeviceId) -> usize {
        self.slots
            .iter()
            .filter_map(|s| s.record)
            .filter(|r| r.device == device)
            .count()
    }
    pub fn audit(&self) -> AuditReport {
        audit::audit(self)
    }
    fn retire_slot(&mut self, index: usize) {
        self.slots[index].record = None;
        if !self.slots[index].generation.advance() {
            bump(&mut self.stats.retired_slots);
        }
    }
}

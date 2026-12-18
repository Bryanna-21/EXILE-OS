use super::{
    acknowledgement, admission,
    audit::{self, AuditReport},
    cancellation,
    completion::{self, Terminal},
    completion_token::CompletionToken,
    deferred,
    delivery::DeliveryRecord,
    dispatch,
    error::{J3Error, Result},
    identity::{CompletionOwner, DeliveryIdentity},
    inflight, irq_adapter, j2_adapter,
    policy::DeliveryPolicy,
    queue::QueueEntry,
    recovery,
    request::DeliveryRequest,
    statistics::{self, Statistics},
    timeout,
    types::{DeliveryHandle, DeliveryId, DeliveryState, DispatchOutcome, Slot},
    validation,
};
use crate::{
    irq::IrqTable,
    j2::{handle::BindingHandle, registry::BindingRegistry},
};

pub struct DeliveryCoordinator<const N: usize, const Q: usize> {
    pub(super) tag: u32,
    pub(super) slots: [Slot; N],
    pub(super) queue: [Option<QueueEntry>; Q],
    pub(super) in_flight: u32,
    pub(super) policy: DeliveryPolicy,
    pub(super) stats: Statistics,
    pub(super) last_now: Option<u64>,
}

impl<const N: usize, const Q: usize> DeliveryCoordinator<N, Q> {
    pub fn new(tag: u32, policy: DeliveryPolicy) -> Result<Self> {
        if tag == 0 {
            return Err(J3Error::InvalidRegistryTag);
        }
        if N == 0
            || N > super::policy::MAX_DELIVERY_SLOTS
            || Q > super::policy::MAX_DEFERRED_COMPLETIONS
        {
            return Err(J3Error::InvalidCapacity);
        }
        Ok(Self {
            tag,
            slots: [Slot::new(); N],
            queue: [None; Q],
            in_flight: 0,
            policy,
            stats: Statistics::default(),
            last_now: None,
        })
    }
    pub fn with_conservative_policy(tag: u32) -> Result<Self> {
        Self::new(tag, DeliveryPolicy::conservative())
    }
    pub const fn capacity(&self) -> usize {
        N
    }
    pub const fn queue_capacity(&self) -> usize {
        Q
    }
    pub const fn in_flight(&self) -> u32 {
        self.in_flight
    }
    pub fn queue_len(&self) -> usize {
        self.queue.iter().filter(|v| v.is_some()).count()
    }
    pub fn live(&self) -> usize {
        self.slots.iter().filter(|s| s.record.is_some()).count()
    }
    pub fn statistics(&self) -> Statistics {
        let mut value = self.stats;
        value.current_in_flight = self.in_flight;
        value
    }
    pub fn audit(&self) -> AuditReport {
        audit::audit(self)
    }

    fn check_clock(&mut self, now: u64) -> Result<()> {
        if self.last_now.map(|last| now < last).unwrap_or(false) {
            return Err(J3Error::ClockRegression);
        }
        self.last_now = Some(now);
        Ok(())
    }
    fn locate_handle(&self, handle: &DeliveryHandle) -> Result<usize> {
        if handle.tag != self.tag {
            return Err(J3Error::ForeignHandle);
        }
        self.locate_id(handle.id)
    }
    fn locate_token(&self, token: &CompletionToken) -> Result<usize> {
        if token.tag != self.tag {
            return Err(J3Error::ForeignHandle);
        }
        self.locate_id(token.id)
    }
    fn locate_id(&self, id: DeliveryId) -> Result<usize> {
        let index = id.slot() as usize;
        let slot = self.slots.get(index).ok_or(J3Error::StaleHandle)?;
        if !slot.generation.matches(id.generation()) || slot.record.is_none() {
            return Err(J3Error::StaleHandle);
        }
        Ok(index)
    }
    fn check_owner(record: DeliveryRecord, owner: CompletionOwner) -> Result<()> {
        if record.owner != owner {
            return Err(J3Error::WrongOwner);
        }
        Ok(())
    }
    fn update_deadline(&self, now: u64, deadline: u64) -> Result<()> {
        recovery::validate_deadline(now, deadline)?;
        let span = deadline.checked_sub(now).ok_or(J3Error::InvalidDeadline)?;
        if span > self.policy.max_timeout_ticks() {
            return Err(J3Error::TimeoutTooLong);
        }
        Ok(())
    }

    pub fn admit<const B: usize>(
        &mut self,
        j2: &BindingRegistry<B>,
        binding: &BindingHandle,
        irq: &IrqTable,
        request: DeliveryRequest,
        now: u64,
    ) -> Result<DeliveryHandle> {
        statistics::bump(&mut self.stats.admission_attempts);
        if let Err(error) = self
            .check_clock(now)
            .and_then(|_| self.policy.validate(request, now))
            .and_then(|_| validation::validate_request(request, now))
        {
            statistics::bump(&mut self.stats.rejected);
            return Err(error);
        }
        if self.in_flight >= self.policy.max_in_flight() {
            statistics::bump(&mut self.stats.rejected);
            return Err(J3Error::Capacity);
        }
        let (binding_registry_tag, binding_id) =
            match j2_adapter::validate(j2, binding, irq, request.vector) {
                Ok(value) => value,
                Err(error) => {
                    statistics::bump(&mut self.stats.rejected);
                    return Err(error);
                }
            };
        let index = match admission::find_slot(&self.slots) {
            Ok(index) => index,
            Err(error) => {
                statistics::bump(&mut self.stats.rejected);
                return Err(error);
            }
        };
        let generation = admission::generation_for(&self.slots, index)?;
        let slot = u16::try_from(index).map_err(|_| J3Error::InvalidCapacity)?;
        let id = DeliveryId::new(slot, generation.current());
        let identity = DeliveryIdentity {
            id,
            binding_registry_tag,
            binding: binding_id,
            vector: request.vector,
            sequence: request.sequence,
        };
        if admission::duplicate(&self.slots, &identity) {
            statistics::bump(&mut self.stats.rejected);
            return Err(J3Error::DuplicateIdentity);
        }
        let next = match inflight::acquire(self.in_flight, self.policy.max_in_flight()) {
            Ok(next) => next,
            Err(error) => {
                statistics::bump(&mut self.stats.rejected);
                return Err(error);
            }
        };
        let record = admission::initial_record(identity, request.owner, now, request.deadline);
        self.slots[index].record = Some(record);
        self.in_flight = next;
        self.stats.high_water = self.stats.high_water.max(next);
        statistics::bump(&mut self.stats.admitted);
        Ok(DeliveryHandle { tag: self.tag, id })
    }

    /// Mark that the authoritative IRQ entry path is about to invoke this bound handler.
    ///
    /// The caller must invoke the actual IRQ path immediately after this method succeeds.
    /// Once marked, cancellation and automatic redispatch are forbidden.
    pub fn begin_irq_delivery<const B: usize>(
        &mut self,
        handle: &DeliveryHandle,
        j2: &BindingRegistry<B>,
        binding: &BindingHandle,
        irq: &IrqTable,
        now: u64,
    ) -> Result<()> {
        self.check_clock(now)?;
        let index = self.locate_handle(handle)?;
        let mut record = self.slots[index].record.ok_or(J3Error::StaleHandle)?;
        if record.state != DeliveryState::Admitted || record.dispatch_started {
            return Err(J3Error::InvalidState);
        }
        if timeout::expired(record, now) {
            record.state = DeliveryState::RecoveryRequired;
            self.slots[index].record = Some(record);
            statistics::bump(&mut self.stats.expirations);
            return Err(J3Error::Expired);
        }
        let (tag, id) = match j2_adapter::validate(j2, binding, irq, record.identity.vector) {
            Ok(value) => value,
            Err(error) => return Err(error),
        };
        if !j2_adapter::matches(&record.identity, tag, id) {
            return Err(J3Error::BindingMismatch);
        }
        record.dispatch_started = true;
        record.state = dispatch::begin(record.state)?;
        self.slots[index].record = Some(record);
        statistics::bump(&mut self.stats.dispatch_attempts);
        Ok(())
    }

    /// Record an outcome produced by the authoritative IRQ entry/dispatch path.
    ///
    /// J3 deliberately does not invoke the handler. The caller must supply the outcome
    /// returned by the existing IRQ path after it has run the handler in interrupt context.
    pub fn record_irq_outcome<const B: usize>(
        &mut self,
        handle: &DeliveryHandle,
        j2: &BindingRegistry<B>,
        binding: &BindingHandle,
        irq: &IrqTable,
        irq_outcome: crate::irq::Outcome,
        now: u64,
    ) -> Result<DispatchOutcome> {
        self.check_clock(now)?;
        let index = self.locate_handle(handle)?;
        let mut record = self.slots[index].record.ok_or(J3Error::StaleHandle)?;
        if !record.dispatch_started
            || record.outcome.is_some()
            || !matches!(
                record.state,
                DeliveryState::Dispatching | DeliveryState::RecoveryRequired
            )
        {
            return Err(J3Error::InvalidState);
        }
        if timeout::expired(record, now) {
            record.state = DeliveryState::RecoveryRequired;
            self.slots[index].record = Some(record);
            statistics::bump(&mut self.stats.expirations);
            return Err(J3Error::Expired);
        }
        let (tag, id) = match j2_adapter::validate(j2, binding, irq, record.identity.vector) {
            Ok(value) => value,
            Err(error) => {
                record.state = DeliveryState::RecoveryRequired;
                self.slots[index].record = Some(record);
                return Err(error);
            }
        };
        if !j2_adapter::matches(&record.identity, tag, id) {
            record.state = DeliveryState::RecoveryRequired;
            self.slots[index].record = Some(record);
            return Err(J3Error::BindingMismatch);
        }
        match irq_adapter::translate(irq_outcome) {
            Ok(outcome) => {
                let (state, value) = dispatch::finish(outcome);
                record.state = state;
                record.outcome = Some(value);
                self.slots[index].record = Some(record);
                statistics::bump(&mut self.stats.dispatched);
                Ok(value)
            }
            Err(error) => {
                record.state = DeliveryState::RecoveryRequired;
                self.slots[index].record = Some(record);
                Err(error)
            }
        }
    }

    pub fn acknowledge(
        &mut self,
        handle: &DeliveryHandle,
        owner: CompletionOwner,
        now: u64,
    ) -> Result<()> {
        self.check_clock(now)?;
        let index = self.locate_handle(handle)?;
        let record = self.slots[index].record.ok_or(J3Error::StaleHandle)?;
        Self::check_owner(record, owner)?;
        if let Err(error) = acknowledgement::validate(record, owner, now) {
            if error == J3Error::Expired {
                let mut updated = record;
                updated.state = DeliveryState::RecoveryRequired;
                self.slots[index].record = Some(updated);
                statistics::bump(&mut self.stats.expirations);
            }
            return Err(error);
        }
        if !record.in_flight_counted || self.in_flight == 0 {
            return Err(J3Error::AccountingInvariant);
        }
        self.slots[index]
            .record
            .as_mut()
            .ok_or(J3Error::StaleHandle)?
            .state = DeliveryState::Completing;
        completion::retire(self, index, Terminal::Acknowledged)
    }

    pub fn defer(
        &mut self,
        handle: &DeliveryHandle,
        owner: CompletionOwner,
        now: u64,
        deadline: u64,
    ) -> Result<CompletionToken> {
        self.check_clock(now)?;
        let index = self.locate_handle(handle)?;
        let mut record = self.slots[index].record.ok_or(J3Error::StaleHandle)?;
        Self::check_owner(record, owner)?;
        if record.state != DeliveryState::AwaitingAcknowledgement {
            return Err(J3Error::InvalidState);
        }
        self.update_deadline(now, deadline)?;
        let queue_slot = match deferred::enqueue(&mut self.queue, record.id(), owner, deadline) {
            Ok(slot) => slot,
            Err(error) => {
                if error == J3Error::QueueFull {
                    statistics::bump(&mut self.stats.queue_full);
                }
                return Err(error);
            }
        };
        record.state = DeliveryState::Deferred;
        record.deadline = deadline;
        record.queue_slot = Some(u16::try_from(queue_slot).map_err(|_| J3Error::InvalidCapacity)?);
        self.slots[index].record = Some(record);
        statistics::bump(&mut self.stats.deferred);
        Ok(CompletionToken {
            tag: self.tag,
            id: record.id(),
            owner,
        })
    }

    pub fn complete(&mut self, token: &CompletionToken, now: u64) -> Result<()> {
        self.check_clock(now)?;
        let index = self.locate_token(token)?;
        let mut record = self.slots[index].record.ok_or(J3Error::StaleHandle)?;
        Self::check_owner(record, token.owner)?;
        if !matches!(
            record.state,
            DeliveryState::Deferred | DeliveryState::RecoveryRequired
        ) {
            return Err(J3Error::InvalidState);
        }
        if timeout::expired(record, now) {
            record.state = DeliveryState::RecoveryRequired;
            self.slots[index].record = Some(record);
            statistics::bump(&mut self.stats.expirations);
            return Err(J3Error::Expired);
        }
        if !record.in_flight_counted || self.in_flight == 0 {
            return Err(J3Error::AccountingInvariant);
        }
        let queue_slot = record.queue_slot.ok_or(J3Error::RecoveryRequired)? as usize;
        if let Err(error) = deferred::remove(&mut self.queue, queue_slot, record.id(), record.owner)
        {
            record.state = DeliveryState::RecoveryRequired;
            self.slots[index].record = Some(record);
            return Err(error);
        }
        self.slots[index]
            .record
            .as_mut()
            .ok_or(J3Error::StaleHandle)?
            .state = DeliveryState::Completing;
        completion::retire(self, index, Terminal::Completed)
    }

    pub fn cancel(
        &mut self,
        handle: &DeliveryHandle,
        owner: CompletionOwner,
        now: u64,
    ) -> Result<()> {
        self.check_clock(now)?;
        let index = self.locate_handle(handle)?;
        let record = self.slots[index].record.ok_or(J3Error::StaleHandle)?;
        Self::check_owner(record, owner)?;
        cancellation::permitted(record)?;
        if !record.in_flight_counted || self.in_flight == 0 {
            return Err(J3Error::AccountingInvariant);
        }
        if let Some(queue_slot) = record.queue_slot {
            if let Err(error) =
                deferred::remove(&mut self.queue, queue_slot as usize, record.id(), owner)
            {
                let mut pending = record;
                pending.state = DeliveryState::RecoveryRequired;
                self.slots[index].record = Some(pending);
                return Err(error);
            }
        }
        self.slots[index]
            .record
            .as_mut()
            .ok_or(J3Error::StaleHandle)?
            .state = DeliveryState::Completing;
        completion::retire(self, index, Terminal::Cancelled)
    }

    pub fn expire(&mut self, now: u64) -> Result<usize> {
        self.check_clock(now)?;
        let mut count = 0usize;
        for slot in self.slots.iter_mut() {
            if let Some(mut record) = slot.record {
                if matches!(
                    record.state,
                    DeliveryState::Admitted
                        | DeliveryState::AwaitingAcknowledgement
                        | DeliveryState::Deferred
                ) && timeout::expired(record, now)
                {
                    record.state = DeliveryState::RecoveryRequired;
                    slot.record = Some(record);
                    count = count.saturating_add(1);
                }
            }
        }
        for _ in 0..count {
            statistics::bump(&mut self.stats.expirations);
        }
        Ok(count)
    }

    pub fn recover_completion(
        &mut self,
        token: &CompletionToken,
        now: u64,
        new_deadline: u64,
    ) -> Result<()> {
        self.check_clock(now)?;
        self.update_deadline(now, new_deadline)?;
        let index = self.locate_token(token)?;
        let mut record = self.slots[index].record.ok_or(J3Error::StaleHandle)?;
        Self::check_owner(record, token.owner)?;
        recovery::recover_deferred(&mut record, &self.queue, now, new_deadline)?;
        let queue_slot = record.queue_slot.ok_or(J3Error::RecoveryRequired)? as usize;
        let entry = self
            .queue
            .get(queue_slot)
            .and_then(|value| *value)
            .ok_or(J3Error::QueueInvariant)?;
        self.queue[queue_slot] = Some(QueueEntry {
            id: entry.id,
            owner: entry.owner,
            deadline: new_deadline,
        });
        self.slots[index].record = Some(record);
        statistics::bump(&mut self.stats.recoveries);
        Ok(())
    }

    pub fn recover_delivery(
        &mut self,
        handle: &DeliveryHandle,
        owner: CompletionOwner,
        now: u64,
        new_deadline: u64,
    ) -> Result<()> {
        self.check_clock(now)?;
        self.update_deadline(now, new_deadline)?;
        let index = self.locate_handle(handle)?;
        let mut record = self.slots[index].record.ok_or(J3Error::StaleHandle)?;
        Self::check_owner(record, owner)?;
        if record.state != DeliveryState::RecoveryRequired || record.queue_slot.is_some() {
            return Err(J3Error::InvalidState);
        }
        if record.dispatch_started && record.outcome.is_none() {
            // Extend the reconciliation window without returning to Admitted: the handler
            // may already have run, so replay and cancellation remain forbidden.
            record.deadline = new_deadline;
            self.slots[index].record = Some(record);
            statistics::bump(&mut self.stats.recoveries);
            return Ok(());
        }
        record.deadline = new_deadline;
        record.state = if record.outcome.is_some() {
            DeliveryState::AwaitingAcknowledgement
        } else {
            DeliveryState::Admitted
        };
        self.slots[index].record = Some(record);
        statistics::bump(&mut self.stats.recoveries);
        Ok(())
    }

    pub fn state(&self, handle: &DeliveryHandle) -> Result<DeliveryState> {
        Ok(self.slots[self.locate_handle(handle)?]
            .record
            .ok_or(J3Error::StaleHandle)?
            .state)
    }
    pub fn outcome(&self, handle: &DeliveryHandle) -> Result<Option<DispatchOutcome>> {
        Ok(self.slots[self.locate_handle(handle)?]
            .record
            .ok_or(J3Error::StaleHandle)?
            .outcome)
    }
}

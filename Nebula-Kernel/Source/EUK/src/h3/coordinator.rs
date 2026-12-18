use super::{
    accounting::Accounting,
    audit,
    candidate::Candidate,
    config::H3Config,
    eligibility,
    error::H3Error,
    executor,
    planner::Plan,
    policy::{ConservativePolicy, ReclaimPolicy},
    pressure,
    priority::Priority,
    reclaim_queue::ReclaimQueue,
    record::AllocationId,
    registry::Registry,
    reservation::{PhysicalReservation, ReservationBook},
    state::LifecycleState,
    statistics::H3Statistics,
    transaction::{ReclaimTransaction, TransactionId, TransactionState},
};
use crate::h2::{handle::H2FrameHandle, owner::FrameOwner, ownership::H2Memory, pin::PinGuard};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct H3Pin {
    slot: usize,
    generation: u32,
}
struct PinRecord {
    allocation: AllocationId,
    guard: PinGuard,
    generation: u32,
}

/// Successful release of H3's H2 lease. `pages` is the allocation size whose
/// H3 lease was relinquished; H2 may keep the physical frames alive while other
/// valid H2 leases or pins still exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReclaimOutcome {
    pub id: AllocationId,
    pub pages: u64,
    pub transaction: TransactionId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BatchOutcome {
    pub attempted: usize,
    pub reclaimed: usize,
    pub pages_relinquished: u64,
    pub failed: Option<(AllocationId, H3Error)>,
}

#[derive(Debug)]
pub struct RegistrationFailure {
    pub error: H3Error,
    pub handle: H2FrameHandle,
}

pub struct Reclaimer<'m, 'a, const R: usize, const A: usize, const N: usize> {
    memory: &'m mut H2Memory<'a, R, A, N>,
    pub(crate) registry: Registry<N>,
    pins: [Option<PinRecord>; N],
    pin_generations: [u32; N],
    pin_retired: [bool; N],
    reservations: ReservationBook<N>,
    queue: ReclaimQueue<N>,
    config: H3Config,
    next_transaction: u64,
    accounting: Accounting,
}
impl<'m, 'a, const R: usize, const A: usize, const N: usize> Reclaimer<'m, 'a, R, A, N> {
    pub fn new(memory: &'m mut H2Memory<'a, R, A, N>, config: H3Config) -> Result<Self, H3Error> {
        Self::try_new(memory, config).map_err(|(error, _memory)| error)
    }

    /// Constructor variant for ownership-sensitive callers. On failure it returns the
    /// original exclusive H2Memory borrow, allowing the caller to reconstruct its handoff.
    pub fn try_new(
        memory: &'m mut H2Memory<'a, R, A, N>,
        config: H3Config,
    ) -> Result<Self, (H3Error, &'m mut H2Memory<'a, R, A, N>)> {
        if !config.validate() {
            return Err((H3Error::InvalidTransition, memory));
        }
        let queue_capacity = config.queue_capacity.min(N);
        let queue = match ReclaimQueue::with_limit(queue_capacity) {
            Ok(queue) => queue,
            Err(error) => return Err((error, memory)),
        };
        Ok(Self {
            memory,
            registry: Registry::new(),
            pins: core::array::from_fn(|_| None),
            pin_generations: [1; N],
            pin_retired: [false; N],
            reservations: ReservationBook::new(),
            queue,
            config,
            next_transaction: 1,
            accounting: Accounting::default(),
        })
    }
    #[cfg(any(test, euk_h4_test))]
    pub fn inject_rollback_pending_for_test(&mut self, id: AllocationId) -> Result<(), H3Error> {
        let record = self.registry.get_mut(id)?;
        record.state.transition(LifecycleState::Eligible)?;
        record.state.transition(LifecycleState::Planned)?;
        record.state.transition(LifecycleState::Reclaiming)?;
        record.state.transition(LifecycleState::RollbackPending)?;
        Ok(())
    }

    pub fn register(
        &mut self,
        handle: H2FrameHandle,
        owner: FrameOwner,
        priority: Priority,
        reclaimable: bool,
    ) -> Result<AllocationId, RegistrationFailure> {
        let validation = if !self.memory.validate(&handle) {
            Err(H3Error::Ownership)
        } else {
            self.memory
                .owner(&handle)
                .map_err(H3Error::from)
                .and_then(|actual| {
                    if actual == owner {
                        Ok(())
                    } else {
                        Err(H3Error::Ownership)
                    }
                })
        };
        if let Err(error) = validation {
            return Err(RegistrationFailure { error, handle });
        }
        self.registry
            .insert(handle, owner, priority, reclaimable)
            .map_err(|(error, handle)| RegistrationFailure { error, handle })
    }
    pub fn retain(&mut self, id: AllocationId) -> Result<(), H3Error> {
        let record = self.registry.get_mut(id)?;
        if record.state.terminal() {
            return Err(H3Error::AlreadyReclaimed);
        }
        record.references = record
            .references
            .checked_add(1)
            .ok_or(H3Error::ArithmeticOverflow)?;
        Ok(())
    }
    pub fn release_reference(&mut self, id: AllocationId) -> Result<(), H3Error> {
        let record = self.registry.get_mut(id)?;
        record.references = record
            .references
            .checked_sub(1)
            .ok_or(H3Error::InvalidTransition)?;
        Ok(())
    }
    pub fn pin(&mut self, id: AllocationId) -> Result<H3Pin, H3Error> {
        let slot = self
            .pins
            .iter()
            .enumerate()
            .position(|(i, p)| p.is_none() && !self.pin_retired[i])
            .ok_or(H3Error::Capacity)?;
        let record = self.registry.get_mut(id)?;
        let next_pins = record
            .pins
            .checked_add(1)
            .ok_or(H3Error::ArithmeticOverflow)?;
        let handle = record.handle.as_ref().ok_or(H3Error::InvalidId)?;
        let guard = self.memory.pin(handle)?;
        record.pins = next_pins;
        let generation = self.pin_generations[slot];
        self.pins[slot] = Some(PinRecord {
            allocation: id,
            guard,
            generation,
        });
        Ok(H3Pin { slot, generation })
    }
    pub fn unpin(&mut self, pin: H3Pin) -> Result<(), H3Error> {
        let entry = self.pins.get_mut(pin.slot).ok_or(H3Error::InvalidId)?;
        let record = entry.as_mut().ok_or(H3Error::InvalidId)?;
        super::generation::validate(record.generation, pin.generation)?;
        let id = record.allocation;
        if self.registry.get(id)?.pins == 0 {
            return Err(H3Error::InvariantViolation);
        }
        self.memory.unpin(&mut record.guard)?;
        *entry = None;
        if let Some(next) = self.pin_generations[pin.slot].checked_add(1) {
            self.pin_generations[pin.slot] = next;
        } else {
            self.pin_retired[pin.slot] = true;
        }
        let allocation = self.registry.get_mut(id)?;
        allocation.pins = allocation
            .pins
            .checked_sub(1)
            .ok_or(H3Error::InvariantViolation)?;
        Ok(())
    }
    pub fn reserve(&mut self, range: PhysicalReservation) -> Result<usize, H3Error> {
        self.reservations.reserve(range)
    }
    pub fn unreserve(&mut self, slot: usize) -> Result<(), H3Error> {
        self.reservations.release(slot)
    }
    pub fn plan(&self, policy: &impl ReclaimPolicy) -> Result<Plan<N>, H3Error> {
        let mut plan = Plan::new();
        for (id, record) in self.registry.iter() {
            if record.state == LifecycleState::Registered
                || record.state == LifecycleState::Eligible
            {
                let candidate = Candidate {
                    id,
                    pages: record.pages,
                    priority: record.priority,
                    cost: record.attempts as u32,
                    reclaimable: record.reclaimable,
                };
                if policy.permits(&candidate)
                    && eligibility::check(self.memory, record, record.owner, &self.reservations)
                        .is_ok()
                {
                    plan.push(policy, candidate)?;
                }
            }
        }
        Ok(plan)
    }
    pub fn request(&mut self, id: AllocationId) -> Result<(), H3Error> {
        self.accounting.request();
        let record = self.registry.get(id)?;
        if record.state == LifecycleState::Eligible {
            return Ok(());
        }
        eligibility::check(self.memory, record, record.owner, &self.reservations)?;
        let candidate = Candidate {
            id,
            pages: record.pages,
            priority: record.priority,
            cost: record.attempts as u32,
            reclaimable: record.reclaimable,
        };
        if !self.policy().permits(&candidate) {
            return Err(H3Error::NotReclaimable);
        }
        if !record.state.can_transition(LifecycleState::Eligible) {
            return Err(H3Error::InvalidTransition);
        }
        self.queue.push(candidate)?;
        self.registry
            .get_mut(id)?
            .state
            .transition(LifecycleState::Eligible)?;
        Ok(())
    }
    pub fn reclaim(&mut self, id: AllocationId) -> Result<ReclaimOutcome, H3Error> {
        let record = self.registry.get(id)?;
        if record.attempts >= self.config.max_retries && record.attempts != 0 {
            return Err(H3Error::RetryLimit);
        }
        eligibility::check(self.memory, record, record.owner, &self.reservations)?;
        let candidate = Candidate {
            id,
            pages: record.pages,
            priority: record.priority,
            cost: record.attempts as u32,
            reclaimable: record.reclaimable,
        };
        if !self.policy().permits(&candidate) {
            return Err(H3Error::NotReclaimable);
        }

        // Reserve the transaction id before changing lifecycle state. Exhaustion
        // must not strand an allocation in Planned without a transaction.
        let transaction_id = TransactionId(self.next_transaction);
        let next_transaction = self
            .next_transaction
            .checked_add(1)
            .ok_or(H3Error::ArithmeticOverflow)?;
        if record.state == LifecycleState::Registered {
            self.registry
                .get_mut(id)?
                .state
                .transition(LifecycleState::Eligible)?;
        }
        self.registry
            .get_mut(id)?
            .state
            .transition(LifecycleState::Planned)?;
        self.queue.remove(id);
        self.registry.get_mut(id)?.transaction = Some(transaction_id.0);
        self.next_transaction = next_transaction;
        let mut transaction = ReclaimTransaction::begin(transaction_id, id);
        let pages = match executor::execute(self.memory, &mut self.registry, id, &mut transaction) {
            Ok(pages) => pages,
            Err(error) => {
                self.accounting.failure();
                return Err(error);
            }
        };
        self.accounting.success(pages);
        Ok(ReclaimOutcome {
            id,
            pages,
            transaction: transaction_id,
        })
    }
    pub fn reclaim_next(&mut self) -> Result<Option<ReclaimOutcome>, H3Error> {
        match self.queue.pop() {
            Some(candidate) => self.reclaim(candidate.id).map(Some),
            None => Ok(None),
        }
    }
    /// Execute independent one-allocation transactions in order. If one fails,
    /// prior releases remain committed and are reported; no false global rollback.
    pub fn reclaim_batch(&mut self, ids: &[AllocationId]) -> BatchOutcome {
        let mut out = BatchOutcome::default();
        for id in ids {
            out.attempted = out.attempted.saturating_add(1);
            match self.reclaim(*id) {
                Ok(done) => {
                    out.reclaimed = out.reclaimed.saturating_add(1);
                    out.pages_relinquished = out.pages_relinquished.saturating_add(done.pages);
                }
                Err(error) => {
                    out.failed = Some((*id, error));
                    break;
                }
            }
        }
        out
    }
    pub fn protect(&mut self, id: AllocationId) -> Result<(), H3Error> {
        self.registry
            .get_mut(id)?
            .state
            .transition(LifecycleState::Protected)?;
        self.queue.remove(id);
        Ok(())
    }
    pub fn defer(&mut self, id: AllocationId) -> Result<(), H3Error> {
        super::deferred::defer(&mut self.registry, id)?;
        self.queue.remove(id);
        Ok(())
    }
    pub fn recover(&mut self, id: AllocationId) -> Result<(), H3Error> {
        super::recovery::recover(self.memory, &mut self.registry, id)
    }
    pub fn quarantine(&mut self, id: AllocationId) -> Result<(), H3Error> {
        self.registry
            .get_mut(id)?
            .state
            .transition(LifecycleState::Quarantined)?;
        self.queue.remove(id);
        Ok(())
    }
    pub fn audit(&self) -> Result<(), H3Error> {
        audit::audit(self.memory, &self.registry)
    }
    pub fn statistics(&self) -> H3Statistics {
        let mut out = H3Statistics {
            accounting: self.accounting,
            ..H3Statistics::default()
        };
        for (_, r) in self.registry.iter() {
            out.live_records += if r.state.terminal() { 0 } else { 1 };
            out.pinned_records += if r.pins > 0 { 1 } else { 0 };
            out.referenced_records += if r.references > 0 { 1 } else { 0 };
            match r.state {
                LifecycleState::Eligible | LifecycleState::Planned => out.eligible_records += 1,
                LifecycleState::Protected => out.protected_records += 1,
                LifecycleState::Deferred => out.deferred_records += 1,
                LifecycleState::Quarantined => out.quarantined_records += 1,
                _ => {}
            }
        }
        let h2 = self.memory.stats();
        out.pressure = pressure::classify(
            h2.frames.available_frames,
            h2.frames.eligible_frames,
            self.config.elevated_free_percent,
            self.config.high_free_percent,
            self.config.critical_free_percent,
        );
        out
    }
    pub fn policy(&self) -> ConservativePolicy {
        ConservativePolicy
    }
    pub fn retry_limit(&self) -> u8 {
        self.config.max_retries
    }
    pub fn queued(&self) -> usize {
        self.queue.len()
    }
    pub fn registry(&self) -> &Registry<N> {
        &self.registry
    }
    pub fn memory_stats(&self) -> crate::h2::stats::H2Stats {
        self.memory.stats()
    }
    pub fn transaction_state(tx: &ReclaimTransaction) -> TransactionState {
        tx.state
    }
}

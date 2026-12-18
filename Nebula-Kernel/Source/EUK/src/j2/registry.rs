use super::{
    audit::{self, AuditReport},
    binding::{BindingRecord, Slot},
    error::{J2Error, Result},
    handle::BindingHandle,
    irq_adapter::{self, IrqOperations},
    j1_adapter,
    lifecycle::BindingState,
    request::BindRequest,
    statistics::{Statistics, bump},
    transaction,
    types::BindingId,
    validation,
};
use crate::{
    i1::device::DeviceTable,
    j1::{handle::InterruptHandle, registry::InterruptRegistry},
};
pub struct BindingRegistry<const N: usize> {
    tag: u32,
    slots: [Slot; N],
    stats: Statistics,
}
impl<const N: usize> BindingRegistry<N> {
    pub fn new(tag: u32) -> Result<Self> {
        if tag == 0 {
            return Err(J2Error::InvalidRegistryTag);
        }
        Ok(Self {
            tag,
            slots: [Slot::new(); N],
            stats: Statistics::default(),
        })
    }
    pub const fn capacity(&self) -> usize {
        N
    }
    pub fn live(&self) -> usize {
        self.slots.iter().filter(|s| s.record.is_some()).count()
    }
    pub const fn statistics(&self) -> Statistics {
        self.stats
    }
    fn locate(&self, h: &BindingHandle) -> Result<usize> {
        if h.tag != self.tag {
            return Err(J2Error::ForeignHandle);
        }
        let i = h.id.slot() as usize;
        let s = self.slots.get(i).ok_or(J2Error::StaleHandle)?;
        if !s.generation.matches(h.id.generation()) || s.record.is_none() {
            return Err(J2Error::StaleHandle);
        }
        Ok(i)
    }
    pub fn bind<const J: usize, const V: usize, const D: usize, Q: IrqOperations + ?Sized>(
        &mut self,
        j1: &mut InterruptRegistry<J, V>,
        lease: &InterruptHandle,
        devices: &DeviceTable<D>,
        irq: &Q,
        req: BindRequest,
    ) -> Result<BindingHandle> {
        bump(&mut self.stats.bind_attempts);
        let i = self
            .slots
            .iter()
            .position(|s| s.record.is_none() && !s.generation.retired())
            .ok_or(J2Error::Capacity)?;
        let slot = u16::try_from(i).map_err(|_| J2Error::Capacity)?;
        let id = BindingId::new(slot, self.slots[i].generation.current());
        let snap = j1_adapter::claim(j1, lease, devices)?;
        let (owner, vectors) = match validation::from_lease(id, snap) {
            Ok(v) => v,
            Err(e) => {
                j1_adapter::release(j1, lease)?;
                return Err(e);
            }
        };
        let irq_owner = match irq_adapter::owner(owner.holder.get()) {
            Ok(v) => v,
            Err(e) => {
                j1_adapter::release(j1, lease)?;
                return Err(e);
            }
        };
        let mut record = BindingRecord {
            owner,
            vectors,
            remaining: 0,
            state: BindingState::Binding,
            irq_owner,
            handler: req.handler,
            cookie: req.cookie,
            obligation_held: true,
            last_error: None,
            primary_error: None,
        };
        self.slots[i].record = Some(record);
        let handle = BindingHandle { tag: self.tag, id };
        let mut failed = None;
        for (index, lease_vector) in vectors.iter().enumerate() {
            let v = lease_vector.vector;
            match super::registration::publish(irq, v, irq_owner, req.handler, req.cookie) {
                Ok(()) => record.remaining |= 1u32 << index,
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        }
        if let Some(e) = failed {
            record.state = BindingState::RecoveryRequired;
            record.last_error = Some(e);
            record.primary_error = Some(e);
            let rollback = transaction::rollback(&mut record, irq);
            if let Err(cleanup_error) = rollback {
                record.last_error = Some(cleanup_error);
                self.slots[i].record = Some(record);
                bump(&mut self.stats.bind_failures);
                return Ok(handle);
            }
            if record.remaining == 0 {
                match j1_adapter::release(j1, lease) {
                    Ok(()) => {
                        record.obligation_held = false;
                        self.retire(i);
                        bump(&mut self.stats.bind_failures);
                        return Err(e);
                    }
                    Err(release_error) => {
                        record.last_error = Some(release_error);
                        self.slots[i].record = Some(record);
                        bump(&mut self.stats.bind_failures);
                        return Ok(handle);
                    }
                }
            }
            self.slots[i].record = Some(record);
            bump(&mut self.stats.bind_failures);
            return Ok(handle);
        }
        record.state = BindingState::Bound;
        self.slots[i].record = Some(record);
        bump(&mut self.stats.bind_successes);
        self.stats.high_water = self.stats.high_water.max(self.live() as u64);
        Ok(handle)
    }
    fn cleanup<const J: usize, const V: usize, Q: IrqOperations + ?Sized>(
        &mut self,
        i: usize,
        j1: &mut InterruptRegistry<J, V>,
        lease: &InterruptHandle,
        irq: &Q,
    ) -> Result<()> {
        let mut r = self.slots[i].record.ok_or(J2Error::StaleHandle)?;
        let cleanup = super::recovery::retry(&mut r, irq);
        if let Err(e) = cleanup {
            r.state = BindingState::RecoveryRequired;
            r.last_error = Some(e);
            self.slots[i].record = Some(r);
            return Err(e);
        }
        if r.remaining != 0 {
            r.state = BindingState::RecoveryRequired;
            self.slots[i].record = Some(r);
            return Err(J2Error::RecoveryRequired);
        }
        self.slots[i].record = Some(r);
        if r.obligation_held {
            if let Err(e) = j1_adapter::release(j1, lease) {
                r.state = BindingState::RecoveryRequired;
                r.last_error = Some(e);
                self.slots[i].record = Some(r);
                return Err(e);
            }
            r.obligation_held = false;
            r.last_error = None;
            self.slots[i].record = Some(r)
        }
        self.retire(i);
        Ok(())
    }
    fn validate_lease(&self, i: usize, lease: &InterruptHandle) -> Result<()> {
        let r = self.slots[i].record.ok_or(J2Error::StaleHandle)?;
        if r.owner.lease_registry_tag != lease.registry_tag()
            || r.owner.lease != lease.id()
            || r.owner.device != lease.device()
            || r.owner.holder != lease.holder()
        {
            return Err(J2Error::WrongLease);
        }
        Ok(())
    }
    pub fn begin_unregister(&mut self, h: &BindingHandle, lease: &InterruptHandle) -> Result<()> {
        let i = self.locate(h)?;
        self.validate_lease(i, lease)?;
        let r = self.slots[i].record.as_mut().ok_or(J2Error::StaleHandle)?;
        match r.state {
            BindingState::Bound => {
                r.state = BindingState::UnregistrationPending;
                Ok(())
            }
            BindingState::UnregistrationPending => Ok(()),
            _ => Err(J2Error::InvalidState),
        }
    }
    pub fn complete_unregister<const J: usize, const V: usize, Q: IrqOperations + ?Sized>(
        &mut self,
        h: &BindingHandle,
        j1: &mut InterruptRegistry<J, V>,
        lease: &InterruptHandle,
        irq: &Q,
    ) -> Result<()> {
        bump(&mut self.stats.unregister_attempts);
        let i = self.locate(h)?;
        self.validate_lease(i, lease)?;
        let r = self.slots[i].record.ok_or(J2Error::StaleHandle)?;
        if !matches!(
            r.state,
            BindingState::UnregistrationPending | BindingState::RecoveryRequired
        ) {
            return Err(J2Error::InvalidState);
        }
        match self.cleanup(i, j1, lease, irq) {
            Ok(()) => {
                bump(&mut self.stats.unregister_successes);
                Ok(())
            }
            Err(e) => {
                bump(&mut self.stats.unregister_failures);
                Err(e)
            }
        }
    }
    pub fn unregister<const J: usize, const V: usize, Q: IrqOperations + ?Sized>(
        &mut self,
        h: &BindingHandle,
        j1: &mut InterruptRegistry<J, V>,
        lease: &InterruptHandle,
        irq: &Q,
    ) -> Result<()> {
        let state = self.state(h)?;
        if state == BindingState::Bound {
            self.begin_unregister(h, lease)?;
        }
        self.complete_unregister(h, j1, lease, irq)
    }
    pub fn recover<const J: usize, const V: usize, Q: IrqOperations + ?Sized>(
        &mut self,
        h: &BindingHandle,
        j1: &mut InterruptRegistry<J, V>,
        lease: &InterruptHandle,
        irq: &Q,
    ) -> Result<()> {
        let i = self.locate(h)?;
        let r = self.slots[i].record.ok_or(J2Error::StaleHandle)?;
        if r.owner.lease_registry_tag != lease.registry_tag()
            || r.owner.lease != lease.id()
            || r.owner.device != lease.device()
            || r.owner.holder != lease.holder()
        {
            return Err(J2Error::WrongLease);
        }
        if !r.state.is_recoverable() {
            return Err(J2Error::InvalidState);
        }
        bump(&mut self.stats.recovery_attempts);
        match self.cleanup(i, j1, lease, irq) {
            Ok(()) => {
                bump(&mut self.stats.recovery_successes);
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
    pub fn vectors(&self, h: &BindingHandle) -> Result<super::types::VectorList> {
        Ok(self.slots[self.locate(h)?]
            .record
            .ok_or(J2Error::StaleHandle)?
            .vectors)
    }
    pub fn state(&self, h: &BindingHandle) -> Result<BindingState> {
        Ok(self.slots[self.locate(h)?]
            .record
            .ok_or(J2Error::StaleHandle)?
            .state)
    }
    pub fn last_error(&self, h: &BindingHandle) -> Result<Option<J2Error>> {
        Ok(self.slots[self.locate(h)?]
            .record
            .ok_or(J2Error::StaleHandle)?
            .last_error)
    }
    pub fn primary_error(&self, h: &BindingHandle) -> Result<Option<J2Error>> {
        Ok(self.slots[self.locate(h)?]
            .record
            .ok_or(J2Error::StaleHandle)?
            .primary_error)
    }
    pub fn audit<Q: IrqOperations + ?Sized>(&self, irq: &Q) -> AuditReport {
        audit::audit(&self.slots, irq)
    }
    fn retire(&mut self, i: usize) {
        self.slots[i].record = None;
        if !self.slots[i].generation.advance() {
            bump(&mut self.stats.retired_slots)
        }
    }
}

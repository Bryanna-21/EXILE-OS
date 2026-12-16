use super::{
    controller::{ControllerBackend, ControllerKind, RouteRequest, kind_for},
    descriptor::InterruptDescriptor,
    destination::CpuMap,
    error::{I2Error, Result},
    handler::Handler,
    ownership::DeviceDirectory,
    policy::{HardwareAuthorization, HardwareGate, hw_op_for},
    registration::{HandlerToken, owner_for},
    route::{RouteHandle, RouteRecord, RouteState},
    vector_allocator::VectorAllocator,
};
use crate::i1::types::HolderId;
use crate::{e2::device_id::DeviceId, irq::IrqTable};
#[derive(Debug, Clone, Copy)]
pub struct ManagerConfig {
    pub vector_count: u16,
    pub io_apic_present: bool,
    pub allow_message_signalled: bool,
}
impl ManagerConfig {
    pub const fn new(vector_count: u16) -> Self {
        Self {
            vector_count,
            io_apic_present: false,
            allow_message_signalled: false,
        }
    }
}
pub trait BackendSet {
    fn backend(&mut self, kind: ControllerKind) -> Option<&mut dyn ControllerBackend>;
}
#[derive(Clone, Copy)]
struct Slot {
    generation: u32,
    record: Option<RouteRecord>,
    holder: Option<HolderId>,
}
const EMPTY: Slot = Slot {
    generation: 0,
    record: None,
    holder: None,
};
pub struct InterruptManager<'a> {
    pub irqs: &'a IrqTable,
    pub config: ManagerConfig,
    cpus: CpuMap,
    slots: [Slot; 128],
    vectors: VectorAllocator,
}
impl<'a> InterruptManager<'a> {
    pub const fn new(irqs: &'a IrqTable, cpus: CpuMap, config: ManagerConfig) -> Self {
        Self {
            irqs,
            config,
            cpus,
            slots: [EMPTY; 128],
            vectors: VectorAllocator::with_capacity(config.vector_count),
        }
    }
    pub fn create_route<D: DeviceDirectory + ?Sized>(
        &mut self,
        dir: &D,
        backend: &dyn ControllerBackend,
        holder: HolderId,
        d: InterruptDescriptor,
    ) -> Result<RouteHandle> {
        super::policy::authorize_planning()?;
        if let Some(dev) = d.device() {
            if !dir.knows(dev) {
                return Err(I2Error::DeviceUnknown);
            }
        }
        let src = *d.source();
        if self
            .slots
            .iter()
            .filter_map(|s| s.record.as_ref())
            .any(|r| *r.descriptor.source() == src)
        {
            return Err(I2Error::DuplicateRoute);
        }
        let kind = kind_for(&src, self.config.io_apic_present);
        if matches!(source, super::source::InterruptSource::Gsi { .. }) && !self.config.io_apic_present
        {
            return Err(I2Error::Unsupported);
        }
        if backend.kind() != kind {
            return Err(I2Error::Unsupported);
        }
        let capabilities = backend.capabilities();
        if !capabilities.contains(super::controller::Capabilities::ROUTE)
            || (matches!(src, super::source::InterruptSource::Gsi { .. } | super::source::InterruptSource::Msi { .. } | super::source::InterruptSource::Msix { .. })
                && !capabilities.contains(super::controller::Capabilities::AFFINITY))
            || (src.is_message() && !capabilities.contains(super::controller::Capabilities::MESSAGE))
        {
            return Err(I2Error::Unsupported);
        }
        if src.is_message() && !self.config.allow_message_signalled {
            return Err(I2Error::PolicyDenied);
        }
        let dest = self.cpus.select(d.affinity())?;
        let (vector, dynamic_vector) = match src {
            super::source::InterruptSource::Legacy { irq } => (0x20u8 + irq, false),
            _ => (self.vectors.allocate()?, true),
        };
        let req = RouteRequest {
            source: src,
            mode: d.mode(),
            destination: dest,
            vector: super::route::Vector::new(vector),
        };
        let plan = match backend.plan(&req) {
            Ok(p) => p,
            Err(e) => {
                if dynamic_vector {
                    let _ = self.vectors.release(vector);
                }
                return Err(e);
            }
        };
        let Some((i, s)) = self
            .slots
            .iter_mut()
            .enumerate()
            .find(|(_, s)| s.record.is_none() && s.generation != u32::MAX)
        else {
            if dynamic_vector {
                let _ = self.vectors.release(vector);
            }
            return Err(I2Error::RouteCapacity);
        };
        s.generation += 1;
        s.holder = Some(holder);
        s.record = Some(RouteRecord {
            descriptor: d,
            vector,
            destination: dest,
            plan,
            state: RouteState::Planned,
        });
        Ok(RouteHandle {
            slot: i as u16,
            generation: s.generation,
        })
    }
    pub fn route(&self, h: &RouteHandle) -> Result<&RouteRecord> {
        let s = self
            .slots
            .get(h.slot as usize)
            .ok_or(I2Error::RouteNotFound)?;
        if s.generation != h.generation {
            return Err(I2Error::StaleRoute);
        }
        s.record.as_ref().ok_or(I2Error::RouteNotFound)
    }
    fn route_mut(&mut self, h: &RouteHandle) -> Result<&mut RouteRecord> {
        let s = self
            .slots
            .get_mut(h.slot as usize)
            .ok_or(I2Error::RouteNotFound)?;
        if s.generation != h.generation {
            return Err(I2Error::StaleRoute);
        }
        s.record.as_mut().ok_or(I2Error::RouteNotFound)
    }
    pub fn activate_route<G: HardwareGate + ?Sized>(
        &mut self,
        h: &RouteHandle,
        b: &mut dyn ControllerBackend,
        g: &G,
    ) -> Result<()> {
        let (plan, kind, state, vector) = {
            let r = self.route(h)?;
            (
                r.plan,
                kind_for(r.descriptor.source(), self.config.io_apic_present),
                r.state,
                r.vector,
            )
        };
        if state != RouteState::Planned {
            return Err(I2Error::InvalidTransition);
        }
        let owner = owner_for(h.slot, h.generation)?;
        if self.irqs.owner_of(vector) != Some(owner) {
            return Err(I2Error::HandlerNotBound);
        }
        if b.kind() != kind {
            return Err(I2Error::Unsupported);
        }
        let auth = HardwareAuthorization::request(g, hw_op_for(kind))?;
        if let Err(e) = b.apply(&plan, &auth) {
            self.route_mut(h)?.state = RouteState::Failed;
            return Err(e);
        }
        self.route_mut(h)?.state = RouteState::Active;
        Ok(())
    }
    pub fn remove_route<G: HardwareGate + ?Sized>(
        &mut self,
        h: &RouteHandle,
        b: &mut dyn ControllerBackend,
        g: &G,
    ) -> Result<()> {
        let (plan, kind, state, vector) = {
            let r = self.route(h)?;
            (
                r.plan,
                kind_for(r.descriptor.source(), self.config.io_apic_present),
                r.state,
                r.vector,
            )
        };
        if b.kind() != kind {
            return Err(I2Error::Unsupported);
        }
        let owner = owner_for(h.slot, h.generation)?;
        if self.irqs.owner_of(vector) == Some(owner) {
            return Err(I2Error::HandlerAlreadyBound);
        }
        if matches!(state, RouteState::Active | RouteState::Failed) {
            let auth = HardwareAuthorization::request(g, hw_op_for(kind))?;
            b.clear(&plan, &auth)?;
        }
        if vector >= super::vector_allocator::FIRST {
            self.vectors.release(vector)?;
        }
        let s = &mut self.slots[h.slot as usize];
        s.record = None;
        s.holder = None;
        Ok(())
    }
    pub fn register_route_handler(
        &mut self,
        h: &RouteHandle,
        func: Handler,
        cookie: usize,
    ) -> Result<HandlerToken> {
        let r = self.route(h)?;
        if r.state != RouteState::Planned {
            return Err(I2Error::InvalidTransition);
        }
        let vector = r.vector;
        let owner = owner_for(h.slot, h.generation)?;
        self.irqs
            .register(vector, owner, func, cookie)
            .map_err(|_| I2Error::HandlerAlreadyBound)?;
        Ok(HandlerToken {
            route: *h,
            owner,
            vector,
        })
    }
    pub fn remove_handler(&mut self, t: &HandlerToken, holder: HolderId) -> Result<()> {
        let s = self
            .slots
            .get(t.route.slot as usize)
            .ok_or(I2Error::RouteNotFound)?;
        if s.generation != t.route.generation {
            return Err(I2Error::StaleRoute);
        }
        if s.holder != Some(holder) {
            return Err(I2Error::NotOwner);
        }
        let record = s.record.as_ref().ok_or(I2Error::RouteNotFound)?;
        if record.vector != t.vector || owner_for(t.route.slot, t.route.generation)? != t.owner {
            return Err(I2Error::NotOwner);
        }
        self.irqs
            .deregister(t.vector, t.owner)
            .map_err(|_| I2Error::RouteBusy)?;
        Ok(())
    }
    pub fn update_affinity(
        &mut self,
        h: &RouteHandle,
        backend: &dyn ControllerBackend,
        affinity: super::affinity::Affinity,
    ) -> Result<()> {
        super::policy::authorize_planning()?;
        let (descriptor, vector, state) = {
            let route = self.route(h)?;
            (route.descriptor, route.vector, route.state)
        };
        if state != RouteState::Planned {
            return Err(I2Error::InvalidTransition);
        }
        affinity.validate(&self.cpus)?;
        let destination = self.cpus.select(affinity)?;
        let updated = descriptor.with_affinity(affinity);
        let source = *updated.source();
        let kind = kind_for(&source, self.config.io_apic_present);
        if backend.kind() != kind {
            return Err(I2Error::Unsupported);
        }
        let capabilities = backend.capabilities();
        if !capabilities.contains(super::controller::Capabilities::ROUTE)
            || (matches!(source, super::source::InterruptSource::Gsi { .. } | super::source::InterruptSource::Msi { .. } | super::source::InterruptSource::Msix { .. })
                && !capabilities.contains(super::controller::Capabilities::AFFINITY))
            || (matches!(source, super::source::InterruptSource::Msi { .. } | super::source::InterruptSource::Msix { .. })
                && !capabilities.contains(super::controller::Capabilities::MESSAGE))
        {
            return Err(I2Error::Unsupported);
        }
        let plan = backend.plan(&RouteRequest {
            source,
            mode: updated.mode(),
            destination,
            vector: super::route::Vector::new(vector),
        })?;
        let route = self.route_mut(h)?;
        route.descriptor = updated;
        route.destination = destination;
        route.plan = plan;
        Ok(())
    }
    pub fn device_removable(&self, d: DeviceId) -> Result<bool> {
        Ok(!self
            .slots
            .iter()
            .filter_map(|s| s.record.as_ref())
            .any(|r| r.descriptor.device() == Some(d) && r.state != RouteState::Removed))
    }
    pub fn audit(&self) -> super::audit::Audit {
        let n = self.slots.iter().filter(|s| s.record.is_some()).count();
        let a = self
            .slots
            .iter()
            .filter_map(|s| s.record.as_ref())
            .filter(|r| r.state == RouteState::Active)
            .count();
        let mut out = super::audit::Audit::clean(n, a);
        for (i, slot) in self.slots.iter().enumerate() {
            if let Some(record) = slot.record {
                if slot.generation == 0 {
                    out.record(super::audit::Finding::InvalidGeneration);
                }
                if !super::audit::Audit::state_is_valid(record.state) {
                    out.record(super::audit::Finding::InvalidState);
                }
                if record.state == RouteState::Active
                    && owner_for(i as u16, slot.generation).ok().and_then(|owner| {
                        self.irqs
                            .owner_of(record.vector)
                            .map(|actual| actual == owner)
                    }) != Some(true)
                {
                    out.record(super::audit::Finding::EmptyLiveSlot);
                }
                if self.slots[..i]
                    .iter()
                    .filter_map(|s| s.record.as_ref())
                    .any(|old| old.vector == record.vector)
                {
                    out.record(super::audit::Finding::DuplicateVector);
                }
            }
        }
        out
    }
    pub fn routes(&self) -> impl Iterator<Item = &RouteRecord> {
        self.slots.iter().filter_map(|s| s.record.as_ref())
    }
    pub fn cpu_map(&self) -> &CpuMap {
        &self.cpus
    }
}

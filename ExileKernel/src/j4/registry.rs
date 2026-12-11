use crate::j4::{
    accounting::Accounting,
    audit::{AuditReport, mark},
    controller::{ControllerDescriptor, ControllerRecord, ControllerState},
    controller_registry::{ControllerHandle, ControllerSlot},
    controller_registry_ops,
    destination::Destination,
    errors::{J4Error, Result},
    identity::{Key, RouteId},
    route::{RouteRecord, RouteState},
    route_registry::{RouteHandle, RouteSlot},
    routing_policy::RoutingPolicy,
    routing_validation,
    source::{SourceDescriptor, SourceRecord, SourceState},
    source_registry::{SourceHandle, SourceSlot},
    source_registry_ops,
    stats::Statistics,
    transaction::{TransactionHandle, TransactionRecord, TransactionSlot},
    transaction_abort, transaction_commit,
    transaction_state::TransactionState,
};

pub struct InterruptFabric<const C: usize, const S: usize, const R: usize, const T: usize> {
    tag: u32,
    policy: RoutingPolicy,
    controllers: [ControllerSlot; C],
    sources: [SourceSlot; S],
    routes: [RouteSlot; R],
    transactions: [TransactionSlot; T],
    accounting: Accounting,
    stats: Statistics,
    diagnostics: crate::j4::diagnostics::DiagnosticRing<16>,
}
impl<const C: usize, const S: usize, const R: usize, const T: usize> InterruptFabric<C, S, R, T> {
    pub fn new(tag: u32, policy: RoutingPolicy) -> Result<Self> {
        if tag == 0 {
            return Err(J4Error::InvalidRegistryTag);
        }
        if C > 256 || S > 256 || R > 256 || T > 256 {
            return Err(J4Error::Capacity);
        }
        Ok(Self {
            tag,
            policy,
            controllers: [const { ControllerSlot::new() }; C],
            sources: [const { SourceSlot::new() }; S],
            routes: [const { RouteSlot::new() }; R],
            transactions: [const { TransactionSlot::new() }; T],
            accounting: Accounting::default(),
            stats: Statistics::default(),
            diagnostics: crate::j4::diagnostics::DiagnosticRing::new(),
        })
    }
    pub fn register_controller(&mut self, d: ControllerDescriptor) -> Result<ControllerHandle> {
        let next = bump_copy(self.accounting.controller_registrations)?;
        let h = controller_registry_ops::register(&mut self.controllers, self.tag, d)?;
        self.accounting.controller_registrations = next;
        self.refresh_stats();
        Ok(h)
    }
    pub fn register_source(&mut self, d: SourceDescriptor) -> Result<SourceHandle> {
        let next = bump_copy(self.accounting.source_registrations)?;
        let h = source_registry_ops::register(&mut self.sources, self.tag, d)?;
        self.accounting.source_registrations = next;
        self.refresh_stats();
        Ok(h)
    }
    fn controller(&self, h: &ControllerHandle) -> Result<ControllerRecord> {
        let i = controller_registry::locate(&self.controllers, self.tag, h)?;
        let r = self.controllers[i].record.ok_or(J4Error::StaleHandle)?;
        if r.state != ControllerState::Registered {
            return Err(J4Error::InvalidState);
        }
        Ok(r)
    }
    fn source(&self, h: &SourceHandle) -> Result<SourceRecord> {
        let i = source_registry::locate(&self.sources, self.tag, h)?;
        let r = self.sources[i].record.ok_or(J4Error::StaleHandle)?;
        if r.state != SourceState::Registered {
            return Err(J4Error::InvalidState);
        }
        Ok(r)
    }
    fn has_controller_route(&self, k: Key) -> bool {
        self.routes
            .iter()
            .any(|s| s.record.is_some_and(|r| r.controller == k))
    }
    fn has_source_route(&self, k: Key) -> bool {
        self.routes
            .iter()
            .any(|s| s.record.is_some_and(|r| r.source == k))
    }
    pub fn retire_controller(&mut self, h: &ControllerHandle, owner: u32) -> Result<()> {
        let in_use = self.has_controller_route(h.key());
        controller_registry_ops::retire(&mut self.controllers, self.tag, h, owner, in_use)?;
        self.refresh_stats();
        Ok(())
    }
    pub fn retire_source(&mut self, h: &SourceHandle, owner: u32) -> Result<()> {
        let in_use = self.has_source_route(h.key());
        source_registry_ops::retire(&mut self.sources, self.tag, h, owner, in_use)?;
        self.refresh_stats();
        Ok(())
    }
    pub fn prepare_route(
        &mut self,
        c: &ControllerHandle,
        s: &SourceHandle,
        owner: u32,
        destination: Destination,
    ) -> Result<TransactionHandle> {
        match self.prepare_route_inner(c, s, owner, destination) {
            Ok(h) => Ok(h),
            Err(e) => {
                self.record_failure(e);
                Err(e)
            }
        }
    }
    fn prepare_route_inner(
        &mut self,
        c: &ControllerHandle,
        s: &SourceHandle,
        owner: u32,
        destination: Destination,
    ) -> Result<TransactionHandle> {
        if owner == 0 {
            return Err(J4Error::InvalidIdentity);
        }
        let cr = self.controller(c)?;
        let sr = self.source(s)?;
        if owner != sr.descriptor.owner || owner != cr.descriptor.owner {
            return Err(J4Error::WrongOwner);
        }
        routing_validation::validate_pair(&cr, &sr, &self.policy, destination)?;
        let live = self.routes.iter().filter(|x| x.record.is_some()).count();
        if live >= self.policy.max_live_routes as usize {
            return Err(J4Error::Capacity);
        }
        if self
            .routes
            .iter()
            .any(|x| x.record.is_some_and(|r| r.source == s.key()))
        {
            return Err(J4Error::RouteConflict);
        }
        let ri = self
            .routes
            .iter()
            .position(|x| x.record.is_none() && !x.generation.retired)
            .ok_or(J4Error::Capacity)?;
        let ti = self
            .transactions
            .iter()
            .position(|x| x.record.is_none() && !x.generation.retired)
            .ok_or(J4Error::Capacity)?;
        let rgen = self.routes[ri].generation.generation.get();
        let tgen = self.transactions[ti].generation.generation.get();
        let rslot = u16::try_from(ri).map_err(|_| J4Error::Capacity)?;
        let tslot = u16::try_from(ti).map_err(|_| J4Error::Capacity)?;
        let route = RouteRecord {
            id: RouteId(((rgen as u64) << 16) | rslot as u64),
            source: s.key(),
            controller: c.key(),
            destination,
            owner,
            ownership: crate::j4::ownership::Ownership {
                registry_tag: self.tag,
                key: Key::new(rslot, rgen),
                owner,
            },
            state: RouteState::Reserved,
        };
        let tr = TransactionRecord {
            route_slot: rslot,
            route_generation: rgen,
            source: s.key(),
            controller: c.key(),
            state: TransactionState::Reserved,
            route,
        };
        let next = bump_copy(self.accounting.prepared)?;
        self.routes[ri].record = Some(route);
        self.transactions[ti].record = Some(tr);
        self.accounting.prepared = next;
        self.refresh_stats();
        Ok(TransactionHandle {
            tag: self.tag,
            key: Key::new(tslot, tgen),
        })
    }
    pub fn require_recovery(&mut self, h: &TransactionHandle) -> Result<()> {
        let ti = self.locate_txn(h)?;
        let mut tr = self.transactions[ti].record.ok_or(J4Error::StaleHandle)?;
        if tr.state != TransactionState::Reserved {
            return Err(J4Error::InvalidState);
        }
        let ri = tr.route_slot as usize;
        let mut route = self
            .routes
            .get(ri)
            .ok_or(J4Error::AuditFailed)?
            .record
            .ok_or(J4Error::AuditFailed)?;
        if route != tr.route {
            return Err(J4Error::AuditFailed);
        }
        route.state = RouteState::RecoveryRequired;
        tr.route = route;
        tr.state = TransactionState::RecoveryRequired;
        self.routes[ri].record = Some(route);
        self.transactions[ti].record = Some(tr);
        Ok(())
    }
    fn locate_txn(&self, h: &TransactionHandle) -> Result<usize> {
        if h.tag != self.tag {
            return Err(J4Error::ForeignHandle);
        }
        let i = h.key.slot() as usize;
        let s = self.transactions.get(i).ok_or(J4Error::StaleHandle)?;
        if s.generation.retired
            || s.generation.generation.get() != h.key.generation()
            || s.record.is_none()
        {
            return Err(J4Error::StaleHandle);
        }
        Ok(i)
    }
    pub fn commit(&mut self, h: &TransactionHandle) -> Result<RouteHandle> {
        let ti = self.locate_txn(h)?;
        let tr = self.transactions[ti].record.ok_or(J4Error::StaleHandle)?;
        transaction_commit::may_commit(tr.state)?;
        let ri = tr.route_slot as usize;
        let slot = self.routes.get(ri).ok_or(J4Error::AuditFailed)?;
        if slot.generation.retired
            || slot.generation.generation.get() != tr.route_generation
            || slot.record != Some(tr.route)
        {
            return Err(J4Error::AuditFailed);
        }
        self.controller_by_key(tr.controller)?;
        self.source_by_key(tr.source)?;
        let committed = bump_copy(self.accounting.committed)?;
        let route_key = Key::new(tr.route_slot, tr.route_generation);
        let mut route = tr.route;
        route.state = RouteState::Active;
        self.routes[ri].record = Some(route);
        self.transactions[ti].record = None;
        self.transactions[ti].generation.retire();
        self.accounting.committed = committed;
        self.refresh_stats();
        Ok(RouteHandle {
            tag: self.tag,
            key: route_key,
        })
    }
    pub fn abort(&mut self, h: &TransactionHandle) -> Result<()> {
        let ti = self.locate_txn(h)?;
        let tr = self.transactions[ti].record.ok_or(J4Error::StaleHandle)?;
        transaction_abort::may_abort(tr.state)?;
        let ri = tr.route_slot as usize;
        let rs = self.routes.get(ri).ok_or(J4Error::AuditFailed)?;
        if rs.generation.retired
            || rs.generation.generation.get() != tr.route_generation
            || rs.record != Some(tr.route)
        {
            return Err(J4Error::AuditFailed);
        }
        let aborted = bump_copy(self.accounting.aborted)?;
        self.routes[ri].record = None;
        self.routes[ri].generation.retire();
        self.transactions[ti].record = None;
        self.transactions[ti].generation.retire();
        self.accounting.aborted = aborted;
        self.refresh_stats();
        Ok(())
    }
    fn controller_by_key(&self, k: Key) -> Result<ControllerRecord> {
        let s = self
            .controllers
            .get(k.slot() as usize)
            .ok_or(J4Error::StaleHandle)?;
        if s.generation.retired || s.generation.generation.get() != k.generation() {
            return Err(J4Error::StaleHandle);
        }
        s.record
            .filter(|r| r.state == ControllerState::Registered)
            .ok_or(J4Error::StaleHandle)
    }
    fn source_by_key(&self, k: Key) -> Result<SourceRecord> {
        let s = self
            .sources
            .get(k.slot() as usize)
            .ok_or(J4Error::StaleHandle)?;
        if s.generation.retired || s.generation.generation.get() != k.generation() {
            return Err(J4Error::StaleHandle);
        }
        s.record
            .filter(|r| r.state == SourceState::Registered)
            .ok_or(J4Error::StaleHandle)
    }
    fn locate_route(&self, h: &RouteHandle) -> Result<usize> {
        if h.tag != self.tag {
            return Err(J4Error::ForeignHandle);
        }
        let i = h.key.slot() as usize;
        let s = self.routes.get(i).ok_or(J4Error::StaleHandle)?;
        if s.generation.retired
            || s.generation.generation.get() != h.key.generation()
            || s.record.is_none()
        {
            return Err(J4Error::StaleHandle);
        }
        Ok(i)
    }
    pub fn retire_route(&mut self, h: &RouteHandle, owner: u32) -> Result<()> {
        let i = self.locate_route(h)?;
        let r = self.routes[i].record.ok_or(J4Error::StaleHandle)?;
        if r.state != RouteState::Active {
            return Err(J4Error::InvalidState);
        }
        r.ownership.validate(self.tag, h.key, owner)?;
        if r.owner != owner {
            return Err(J4Error::WrongOwner);
        }
        let n = bump_copy(self.accounting.retired_routes)?;
        self.routes[i].record = None;
        self.routes[i].generation.retire();
        self.accounting.retired_routes = n;
        self.refresh_stats();
        Ok(())
    }
    pub fn route_state(&self, h: &RouteHandle) -> Result<RouteState> {
        Ok(self.routes[self.locate_route(h)?]
            .record
            .ok_or(J4Error::StaleHandle)?
            .state)
    }
    pub fn diagnostics(&self) -> &crate::j4::diagnostics::DiagnosticRing<16> {
        &self.diagnostics
    }
    fn record_failure(&mut self, e: J4Error) {
        if let Some(v) = self.accounting.failures.checked_add(1) {
            self.accounting.failures = v
        }
        let _ = self.diagnostics.push(e);
    }
    pub fn accounting(&self) -> Accounting {
        self.accounting
    }
    pub fn statistics(&self) -> Statistics {
        self.stats
    }
    pub fn audit(&self) -> AuditReport {
        let mut a = AuditReport::default();
        for s in &self.controllers {
            if s.record.is_some() {
                a.controllers += 1;
                mark(&mut a, !s.generation.retired)
            }
        }
        for s in &self.sources {
            if s.record.is_some() {
                a.sources += 1;
                mark(&mut a, !s.generation.retired)
            }
        }
        for (route_index, s) in self.routes.iter().enumerate() {
            if let Some(r) = s.record {
                a.routes += 1;
                let route_key = Key::new(route_index as u16, s.generation.generation.get());
                mark(
                    &mut a,
                    !s.generation.retired
                        && r.ownership.validate(self.tag, route_key, r.owner).is_ok(),
                );
                if r.state == RouteState::Reserved || r.state == RouteState::RecoveryRequired {
                    a.reserved_routes += 1;
                    if r.state == RouteState::RecoveryRequired {
                        a.recovery_routes += 1
                    }
                    let found = self
                        .transactions
                        .iter()
                        .filter(|t| t.record.is_some_and(|x| x.route == r))
                        .count();
                    mark(&mut a, found == 1)
                } else {
                    let source = self.source_by_key(r.source);
                    mark(
                        &mut a,
                        self.controller_by_key(r.controller).is_ok()
                            && source.is_ok()
                            && source.is_ok_and(|x| x.descriptor.owner == r.owner),
                    )
                }
            }
        }
        for t in &self.transactions {
            if let Some(r) = t.record {
                a.transactions += 1;
                mark(
                    &mut a,
                    !t.generation.retired
                        && (r.state == TransactionState::Reserved
                            || r.state == TransactionState::RecoveryRequired)
                        && self
                            .routes
                            .get(r.route_slot as usize)
                            .is_some_and(|s| s.record == Some(r.route)),
                )
            }
        }
        for (i, slot) in self.controllers.iter().enumerate() {
            if let Some(record) = slot.record {
                let unique = self
                    .controllers
                    .iter()
                    .skip(i + 1)
                    .filter_map(|x| x.record)
                    .all(|x| x.descriptor.id != record.descriptor.id);
                mark(
                    &mut a,
                    unique && record.state == ControllerState::Registered,
                )
            }
        }
        for (i, slot) in self.sources.iter().enumerate() {
            if let Some(record) = slot.record {
                let unique = self
                    .sources
                    .iter()
                    .skip(i + 1)
                    .filter_map(|x| x.record)
                    .all(|x| x.descriptor.id != record.descriptor.id);
                mark(
                    &mut a,
                    unique
                        && record.state == SourceState::Registered
                        && record.descriptor.owner != 0,
                )
            }
        }
        let within_capacity =
            a.controllers <= C && a.sources <= S && a.routes <= R && a.transactions <= T;
        mark(&mut a, within_capacity);
        let prepared_accounted = self
            .accounting
            .committed
            .checked_add(self.accounting.aborted)
            .and_then(|v| v.checked_add(a.transactions as u64));
        mark(&mut a, prepared_accounted == Some(self.accounting.prepared));
        let retired_accounted = self
            .accounting
            .retired_routes
            .checked_add(self.stats.routes_live as u64);
        mark(&mut a, retired_accounted == Some(self.accounting.committed));
        mark(
            &mut a,
            self.stats.route_high_water >= self.stats.routes_live
                && self.stats.transaction_high_water >= self.stats.transactions_live,
        );
        let counts_match = a.reserved_routes == a.transactions;
        mark(&mut a, counts_match);
        a
    }
    fn refresh_stats(&mut self) {
        self.stats.controllers_live = self
            .controllers
            .iter()
            .filter(|s| s.record.is_some())
            .count() as u16;
        self.stats.sources_live = self.sources.iter().filter(|s| s.record.is_some()).count() as u16;
        self.stats.routes_live = self
            .routes
            .iter()
            .filter(|s| s.record.is_some_and(|r| r.state == RouteState::Active))
            .count() as u16;
        self.stats.transactions_live = self
            .transactions
            .iter()
            .filter(|s| s.record.is_some())
            .count() as u16;
        self.stats.route_high_water = self.stats.route_high_water.max(self.stats.routes_live);
        self.stats.transaction_high_water = self
            .stats
            .transaction_high_water
            .max(self.stats.transactions_live)
    }
}
fn bump_copy(v: u64) -> Result<u64> {
    v.checked_add(1).ok_or(J4Error::CounterOverflow)
}
use crate::j4::controller_registry;
use crate::j4::source_registry;

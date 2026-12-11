//! Narrow boundary between G1/G2 and I1.
//!
//! `PciAdapter` takes a real G1 `PciFunction` plus caller-supplied sizing data, decodes it
//! with G2's pure decoder, cross-checks it against G1's read-only BAR inventory, and reserves
//! the BARs transactionally in I1's registry, mirroring exclusive reservations into a G2
//! `ResourceManager`. It performs no configuration access of any kind.
use crate::e2::device_id::DeviceId;
use crate::g2::registry::{ResourceLease, ResourceManager};
use crate::g2::resource::ResourceOwner;
use crate::pci::PciFunction;

use super::bar_decoder::{RawBar, cross_check_with_g1, decode_bar_set};
use super::device::DeviceTable;
use super::error::{I1Error, Result};
use super::ownership::RamGuard;
use super::registry::ResourceRegistry;
use super::release::{ReleaseSink, release};
use super::reservation::{ReservationHandle, ReservationRequest};
use super::resource::ResourceDescriptor;
use super::types::{HolderId, MAX_BARS, ResourceId, Sharing};

/// G2 mirror: one lease per I1 slot. Only `Exclusive` reservations are mirrored, because G2
/// leases are exclusive by construction.
pub struct G2Mirror<const N: usize, const M: usize> {
    manager: ResourceManager<M>,
    leases: [Option<ResourceLease>; N],
}

impl<const N: usize, const M: usize> G2Mirror<N, M> {
    pub const fn new() -> Self {
        Self {
            manager: ResourceManager::new(),
            leases: [None; N],
        }
    }
    pub fn lease_count(&self) -> usize {
        self.manager.len()
    }
    fn mirror_reserve(
        &mut self,
        id: ResourceId,
        d: &ResourceDescriptor,
        sharing: Sharing,
    ) -> Result<()> {
        if sharing != Sharing::Exclusive {
            return Ok(());
        }
        let slot = self
            .leases
            .get_mut(usize::from(id.slot()))
            .ok_or(I1Error::MirrorFailure)?;
        if slot.is_some() {
            return Err(I1Error::MirrorFailure);
        }
        let lease = self
            .manager
            .reserve(ResourceOwner(d.owner()), d.range().get())
            .map_err(|_| I1Error::MirrorFailure)?;
        *slot = Some(lease);
        Ok(())
    }
}

impl<const N: usize, const M: usize> Default for G2Mirror<N, M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize, const M: usize> ReleaseSink for G2Mirror<N, M> {
    fn release_external(
        &mut self,
        id: ResourceId,
        _: &ResourceDescriptor,
        sharing: Sharing,
    ) -> Result<()> {
        if sharing != Sharing::Exclusive {
            return Ok(());
        }
        let slot = self
            .leases
            .get_mut(usize::from(id.slot()))
            .ok_or(I1Error::MirrorFailure)?;
        match *slot {
            // Already released by an earlier, partially failed attempt: idempotent success.
            None => Ok(()),
            Some(lease) => {
                self.manager
                    .release(lease)
                    .map_err(|_| I1Error::MirrorFailure)?;
                *slot = None;
                Ok(())
            }
        }
    }
}

/// Handles for the BARs of one function.
#[derive(Debug, PartialEq, Eq)]
pub struct BarReservations {
    pub handles: [Option<ReservationHandle>; MAX_BARS],
}

pub struct PciAdapter<const N: usize, const M: usize> {
    pub registry: ResourceRegistry<N>,
    pub mirror: G2Mirror<N, M>,
    pub devices: DeviceTable<N>,
}

impl<const N: usize, const M: usize> PciAdapter<N, M> {
    pub const fn new(tag: u32) -> Self {
        Self {
            registry: ResourceRegistry::new(tag),
            mirror: G2Mirror::new(),
            devices: DeviceTable::new(),
        }
    }

    /// Decode, cross-check against G1 and record a function's BARs. Reserves nothing.
    pub fn register_function(
        &mut self,
        function: &PciFunction,
        device: DeviceId,
        raws: &[RawBar],
    ) -> Result<()> {
        let set = decode_bar_set(raws)?;
        cross_check_with_g1(function, &set)?;
        self.devices.register(device, set)
    }

    fn reserve_one<G: RamGuard>(
        &mut self,
        d: ResourceDescriptor,
        holder: HolderId,
        guard: &G,
    ) -> Result<ReservationHandle> {
        let req = ReservationRequest {
            descriptor: d,
            holder,
            sharing: Sharing::Exclusive,
        };
        let handle = self.registry.reserve(req, guard)?;
        if let Err(e) = self
            .mirror
            .mirror_reserve(handle.id(), &d, Sharing::Exclusive)
        {
            // The mirror never took the lease, so releasing the I1 record is purely local.
            return match release(&mut self.registry, &mut self.mirror, &handle, holder) {
                Ok(()) => Err(e),
                Err(_) => Err(I1Error::RollbackIncomplete),
            };
        }
        Ok(handle)
    }

    /// Reserve every BAR of a registered device, all or nothing. If a rollback step itself
    /// fails the affected records stay `ReleasePending` for `recovery::recover_pending`.
    pub fn reserve_bars<G: RamGuard>(
        &mut self,
        device: DeviceId,
        holder: HolderId,
        guard: &G,
    ) -> Result<BarReservations> {
        let set = *self.devices.bars(device).ok_or(I1Error::DeviceUnknown)?;
        let mut out = BarReservations {
            handles: [None, None, None, None, None, None],
        };
        for bar in set.iter() {
            let step = bar
                .descriptor(device)
                .and_then(|d| self.reserve_one(d, holder, guard));
            match step {
                Ok(h) => out.handles[usize::from(bar.index())] = Some(h),
                Err(e) => {
                    let mut incomplete = false;
                    for slot in out.handles.iter_mut().rev() {
                        if let Some(h) = slot.as_ref() {
                            if release(&mut self.registry, &mut self.mirror, h, holder).is_ok() {
                                *slot = None;
                            } else {
                                incomplete = true;
                            }
                        }
                    }
                    return Err(if incomplete {
                        I1Error::RollbackIncomplete
                    } else {
                        e
                    });
                }
            }
        }
        Ok(out)
    }

    /// Release all handles; failures leave the affected handles in place for retry and the
    /// first error is returned after every handle has been attempted.
    pub fn release_bars(
        &mut self,
        reservations: &mut BarReservations,
        caller: HolderId,
    ) -> Result<()> {
        let mut first = Ok(());
        for slot in reservations.handles.iter_mut().rev() {
            if let Some(h) = slot.as_ref() {
                match release(&mut self.registry, &mut self.mirror, h, caller) {
                    Ok(()) => *slot = None,
                    Err(e) => {
                        if first.is_ok() {
                            first = Err(e);
                        }
                    }
                }
            }
        }
        first
    }
}

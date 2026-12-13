//! The F4 address space: lifecycle + regions + policy over one F3 `PageTableVm`.
//!
//! `AddressSpace` *owns* exactly one `PageTableVm` (so one root, one table store, one
//! recovery ledger) and never touches page tables except through
//! [`page_table`](super::page_table), which calls the F3 operations. Region metadata
//! describes intent; the VM holds the truth, and [`verify`](AddressSpace::verify)
//! cross-checks the two.
//!
//! Consistency model: an operation either completes, fails with the VM and the
//! metadata unchanged, or (only when a rollback itself fails) marks the space
//! *degraded*. A degraded or non-healthy space refuses new mappings and protection
//! changes until [`recover`](AddressSpace::recover) and a passing
//! [`reclaim`](AddressSpace::reclaim) clear it; unmapping and destruction still work.
use super::{
    E4Error, MAX_CPUS,
    identity::{HasRoot, SpaceHandle},
    lifecycle::{Lifecycle, LifecycleState},
    page_table,
    region::RegionIds,
    region_policy::RegionPolicy,
    region_tree::RegionMap,
    scrub::FrameScrubber,
    table_allocator::TableQuota,
    tlb::{ShootdownCallback, TrackedTlb},
    tlb_generation::{TlbGenError, TlbGeneration},
};
use crate::e3::vm::{
    backend::PageTableMemory,
    frame_source::{FrameLease, FrameSource},
    space::{
        MapOwnership, PageTableVm, RecoveryReport, VmConfig, VmCreateError, VmError, VmHealth,
    },
    tlb::TlbInvalidator,
};

pub type Vm<F, B, T, const N: usize, const M: usize> = PageTableVm<F, B, TrackedTlb<T>, N, M>;

pub struct AddressSpace<F, B, T, Z, const N: usize, const M: usize, const R: usize>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
    Z: FrameScrubber,
{
    pub(super) handle: SpaceHandle,
    pub(super) lifecycle: Lifecycle,
    pub(super) vm: Vm<F, B, T, N, M>,
    pub(super) regions: RegionMap<R>,
    pub(super) ids: RegionIds,
    pub(super) policy: RegionPolicy,
    pub(super) quota: TableQuota,
    pub(super) scrubber: Z,
    pub(super) degraded: bool,
    pub(super) last_spurious: Option<(u64, super::permissions::Access)>,
}

/// What is handed back when construction fails, so the caller can retry or release.
pub enum Leftovers<F, B, T: TlbInvalidator, const N: usize> {
    /// Rejected before the VM was built; the parts are untouched.
    Unused { frames: F, backend: B, tlb: T },
    /// The VM could not be built; F3 returns the parts (some may still own frames).
    Failed(VmCreateError<F, B, TrackedTlb<T>, N>),
}

pub struct CreateFailure<F, B, T: TlbInvalidator, Z, const N: usize> {
    pub error: E4Error,
    pub leftovers: Leftovers<F, B, T, N>,
    pub scrubber: Z,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DestroyReport {
    pub pages_unmapped: u64,
    pub frames_released: u64,
    pub regions_dropped: usize,
}

impl<F, B, T, Z, const N: usize, const M: usize, const R: usize> AddressSpace<F, B, T, Z, N, M, R>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
    Z: FrameScrubber,
{
    #[allow(clippy::too_many_arguments)]
    pub fn create(
        handle: SpaceHandle,
        frames: F,
        backend: B,
        tlb: T,
        scrubber: Z,
        cfg: VmConfig,
        policy: RegionPolicy,
        quota: TableQuota,
        local_cpu: u8,
    ) -> Result<Self, CreateFailure<F, B, T, Z, N>> {
        Self::create_with_shootdown(
            handle, frames, backend, tlb, scrubber, cfg, policy, quota, local_cpu, None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_with_shootdown(
        handle: SpaceHandle,
        frames: F,
        backend: B,
        tlb: T,
        scrubber: Z,
        cfg: VmConfig,
        policy: RegionPolicy,
        quota: TableQuota,
        local_cpu: u8,
        shootdown: Option<ShootdownCallback>,
    ) -> Result<Self, CreateFailure<F, B, T, Z, N>> {
        let config_error = if (local_cpu as usize) >= MAX_CPUS {
            Some(E4Error::Config("local cpu out of range"))
        } else if policy.nx_supported != cfg.nx_supported {
            Some(E4Error::Config("policy and VM disagree about NX support"))
        } else if policy.physical_limit > cfg.physical_limit() {
            Some(E4Error::Config(
                "policy allows physical addresses the VM cannot map",
            ))
        } else if quota.limit() == 0 || quota.limit() > N {
            Some(E4Error::Config("table quota must be 1..=table capacity"))
        } else {
            None
        };
        if let Some(error) = config_error {
            return Err(CreateFailure {
                error,
                leftovers: Leftovers::Unused {
                    frames,
                    backend,
                    tlb,
                },
                scrubber,
            });
        }
        let tracked_tlb = match shootdown {
            Some(callback) => TrackedTlb::new_with_callback(tlb, local_cpu, callback),
            None => TrackedTlb::new(tlb, local_cpu),
        };
        let vm = match PageTableVm::new(frames, backend, tracked_tlb, cfg) {
            Ok(vm) => vm,
            Err(e) => {
                return Err(CreateFailure {
                    error: E4Error::Vm(e.kind()),
                    leftovers: Leftovers::Failed(e),
                    scrubber,
                });
            }
        };
        let mut lifecycle = Lifecycle::new();
        // Constructing -> Live cannot fail from a fresh lifecycle.
        let _ = lifecycle.transition(LifecycleState::Live);
        Ok(Self {
            handle,
            lifecycle,
            vm,
            regions: RegionMap::new(),
            ids: RegionIds::new(),
            policy,
            quota,
            scrubber,
            degraded: false,
            last_spurious: None,
        })
    }

    pub const fn handle(&self) -> SpaceHandle {
        self.handle
    }
    pub const fn lifecycle(&self) -> &Lifecycle {
        &self.lifecycle
    }
    pub const fn regions(&self) -> &RegionMap<R> {
        &self.regions
    }
    pub const fn vm(&self) -> &Vm<F, B, T, N, M> {
        &self.vm
    }
    pub const fn policy(&self) -> &RegionPolicy {
        &self.policy
    }
    pub const fn quota(&self) -> &TableQuota {
        &self.quota
    }
    pub const fn is_degraded(&self) -> bool {
        self.degraded
    }
    #[cfg(test)]
    pub(crate) fn tlb(&self) -> &TrackedTlb<T> {
        self.vm.tlb()
    }
    pub fn tlb_generation(&self) -> &TlbGeneration {
        self.vm.tlb().generation()
    }
    pub fn root_physical(&self) -> u64 {
        self.vm.root_physical()
    }
    /// Highest physical address the VM can address (its own configuration).
    pub(super) fn vm_physical_limit(&self) -> u64 {
        self.policy.physical_limit
    }
    pub fn scrubber(&self) -> &Z {
        &self.scrubber
    }

    /// Test and fault-injection access to the underlying VM. Not available in
    /// production builds so nothing can bypass the region bookkeeping.
    #[cfg(test)]
    pub(crate) fn vm_mut(&mut self) -> &mut Vm<F, B, T, N, M> {
        &mut self.vm
    }
    #[cfg(test)]
    pub(crate) fn scrubber_mut(&mut self) -> &mut Z {
        &mut self.scrubber
    }

    pub(super) fn ensure_live(&self) -> Result<(), E4Error> {
        self.lifecycle.require_live()?;
        self.ensure_healthy()
    }

    pub(super) fn ensure_healthy(&self) -> Result<(), E4Error> {
        if self.degraded {
            return Err(E4Error::Degraded);
        }
        match self.vm.health() {
            VmHealth::Healthy => Ok(()),
            VmHealth::CleanupPending => Err(E4Error::RecoveryRequired),
            VmHealth::Poisoned => Err(E4Error::Vm(VmError::Poisoned)),
        }
    }

    pub(super) fn ensure_may_unmap(&self) -> Result<(), E4Error> {
        if !self.lifecycle.may_unmap() {
            return Err(E4Error::Lifecycle(
                super::lifecycle::LifecycleError::NotLive,
            ));
        }
        Ok(())
    }

    pub(super) fn mark_degraded(&mut self) {
        self.degraded = true;
    }

    /// Finishes whatever cleanup F3 still owes (idempotent).
    pub fn recover(&mut self) -> Result<RecoveryReport, E4Error> {
        Ok(self.vm.recover()?)
    }

    /// Zeroes a live, VM-owned data frame. A failure means it must not be mapped.
    pub(super) fn scrub(&mut self, lease: FrameLease) -> Result<(), E4Error> {
        if !self.vm.validate_data_frame(lease) {
            return Err(E4Error::Vm(VmError::InvalidOwnership));
        }
        self.scrubber.scrub(lease).map_err(|_| E4Error::Scrub)
    }

    /// Returns an owned data frame after its mapping is gone.
    /// Scrubbing must succeed before the allocator can reuse the frame.
    pub(super) fn release_owned(&mut self, ownership: MapOwnership) -> Result<bool, E4Error> {
        match ownership {
            MapOwnership::Borrowed => Ok(false),
            MapOwnership::Owned(lease) => {
                if let Err(e) = self.scrub(lease) {
                    self.degraded = true;
                    return Err(e);
                }
                self.vm.release_frame(lease).map_err(|e| {
                    self.degraded = true;
                    E4Error::Vm(e)
                })?;
                Ok(true)
            }
        }
    }

    /// Releases data frames the VM still tracks that no mapping uses. They exist only
    /// after a failed release (F3 keeps the lease so the release can be retried).
    pub(super) fn release_stranded(&mut self) -> Result<u64, E4Error> {
        let mut released = 0;
        loop {
            let stranded = self.vm.data_frames().find(|l| {
                !self
                    .vm
                    .mappings()
                    .any(|m| m.ownership == MapOwnership::Owned(*l))
            });
            let Some(lease) = stranded else {
                return Ok(released);
            };
            // Retain ownership if scrubbing fails; a later cleanup may retry.
            if let Err(e) = self.scrub(lease) {
                self.degraded = true;
                return Err(e);
            }
            if let Err(e) = self.vm.release_frame(lease) {
                self.degraded = true;
                return Err(E4Error::Vm(e));
            }
            released += 1;
        }
    }

    /// Releases a guard reservation if it is still present.
    ///
    /// This is retry-safe: a previous cleanup attempt may already have
    /// released the reservation while retaining the region metadata.
    pub(super) fn release_guard_if_reserved(
        &mut self,
        start: u64,
    ) -> Result<(), E4Error> {
        if self.vm.guard_reserved(start) {
            self.vm.release_guard(start).map_err(E4Error::Vm)?;
        }
        Ok(())
    }

    /// Releases every mapping, frame, guard and table and ends the space's life.
    /// Recoverable partial-cleanup failures may be retried while the VM remains usable.
    pub fn destroy(&mut self) -> Result<DestroyReport, E4Error> {
        if self.lifecycle.state() == LifecycleState::Destroyed {
            return Err(E4Error::Lifecycle(
                super::lifecycle::LifecycleError::IllegalTransition {
                    from: LifecycleState::Destroyed,
                    to: LifecycleState::Destroyed,
                },
            ));
        }
        if self.lifecycle.activations() != 0 {
            return Err(E4Error::Lifecycle(
                super::lifecycle::LifecycleError::StillActive,
            ));
        }
        if self.vm.tlb().generation().remote_pending() != 0 {
            return Err(E4Error::Tlb(TlbGenError::RemotePending));
        }
        if self.lifecycle.state() != LifecycleState::Draining {
            self.lifecycle.transition(LifecycleState::Draining)?;
        }
        if self.vm.health() != VmHealth::Healthy {
            self.vm.recover()?;
        }
        let mut report = DestroyReport {
            pages_unmapped: 0,
            frames_released: 0,
            regions_dropped: 0,
        };
        loop {
            let next = self.vm.mappings().next().copied();
            let Some(record) = next else { break };
            let outcome = if record.huge {
                page_table::unmap_huge_page(&mut self.vm, record.virtual_address)?
            } else {
                page_table::unmap_page(&mut self.vm, record.virtual_address)?
            };
            report.pages_unmapped += if record.huge { 512 } else { 1 };
            if self.release_owned(outcome.page.ownership)? {
                report.frames_released += 1;
            }
            if outcome.cleanup_pending {
                self.vm.recover()?;
            }
        }
        report.frames_released += self.release_stranded()?;
        for i in 0..self.regions.len() {
            let guard_start = self
                .regions
                .at(i)
                .filter(|r| r.is_guard())
                .map(|r| r.range.start());
            if let Some(start) = guard_start {
                if let Err(e) = self.release_guard_if_reserved(start) {
                    self.degraded = true;
                    return Err(e);
                }
            }
        }
        while self.regions.remove_at(0).is_some() {
            report.regions_dropped += 1;
        }
        match self.vm.teardown() {
            Ok(()) | Err(VmError::AlreadyTornDown) => {}
            Err(e) => return Err(E4Error::Vm(e)),
        }
        self.lifecycle.transition(LifecycleState::Destroyed)?;
        Ok(report)
    }
}

impl<F, B, T, Z, const N: usize, const M: usize, const R: usize> HasRoot
    for AddressSpace<F, B, T, Z, N, M, R>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
    Z: FrameScrubber,
{
    fn root_physical(&self) -> u64 {
        self.vm.root_physical()
    }
}

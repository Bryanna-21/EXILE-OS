//! Address-space activation interface and CR3-transition validation (F4).
//!
//! This module decides *whether* a switch is legal and keeps the bookkeeping
//! (lifecycle activation counts, per-CPU TLB generations, which space each CPU runs).
//! The act of loading a root is behind RootLoader. A host model and an opt-in
//! x86-64 bare-metal CR3 loader are provided. The hardware loader is only valid for
//! roots that share the verified U2 kernel/identity template; QEMU evidence is separate
//! from physical-hardware acceptance.
//!
//! Assumptions (documented, not hidden): roots are loaded without PCID (CR3 low bits
//! zero), so a CR3 load flushes every non-global translation of the CPU; F4 maps no
//! global pages. A space that is stale for a CPU therefore becomes synchronized by the
//! load itself.
use super::{
    AddressSpace, MAX_CPUS,
    canonical::is_page_aligned,
    identity::{HandleError, SpaceHandle, SpaceTable},
    lifecycle::{Lifecycle, LifecycleError},
    scrub::FrameScrubber,
    tlb_generation::{TlbGenError, TlbGeneration},
};
use crate::e3::vm::{
    backend::PageTableMemory, frame_source::FrameSource, geometry::PHYS_ADDR_MASK,
    tlb::TlbInvalidator,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootError {
    Null,
    Unaligned,
    /// Bits outside the architectural physical-address mask are set.
    ReservedBits,
    BeyondPhysicalLimit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadError {
    Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivationError {
    BadCpu,
    Handle(HandleError),
    Lifecycle(LifecycleError),
    Tlb(TlbGenError),
    Root(RootError),
    /// The space is degraded or its VM is not healthy.
    Unhealthy,
    /// The CPU already runs this space.
    AlreadyActive,
    /// The CPU runs no space managed here.
    NothingActive,
    Loader(LoadError),
    /// The loader's current root is not the one this manager last loaded.
    UnexpectedCurrentRoot {
        expected: u64,
        found: u64,
    },
    /// After the load the loader reports a different root than requested.
    LoadMismatch {
        requested: u64,
        found: u64,
    },
    /// The space is running on a CPU.
    SpaceInUse,
}

macro_rules! from_activation {
    ($($ty:ty => $v:ident),*) => { $(impl From<$ty> for ActivationError { fn from(e: $ty) -> Self { Self::$v(e) } })* };
}
from_activation!(HandleError => Handle, LifecycleError => Lifecycle, TlbGenError => Tlb, RootError => Root, LoadError => Loader);

/// Checks a value destined for CR3 (without PCID).
pub fn validate_root(root: u64, physical_limit: u64) -> Result<(), RootError> {
    if root == 0 {
        return Err(RootError::Null);
    }
    if !is_page_aligned(root) {
        return Err(RootError::Unaligned);
    }
    if root & !PHYS_ADDR_MASK != 0 {
        return Err(RootError::ReservedBits);
    }
    if root >= physical_limit {
        return Err(RootError::BeyondPhysicalLimit);
    }
    Ok(())
}

/// The act of making a page-table root current on the calling CPU.
pub trait RootLoader {
    fn current_root(&self) -> u64;
    /// Loads `root`; on `Ok`, `current_root` must report it.
    fn load_root(&mut self, root: u64) -> Result<(), LoadError>;
}

/// Bare-metal CR3 loader for the x86-64 U2 kernel root and its derived address spaces.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub struct X86_64RootLoader {
    port: crate::u2::cr3::HwCr3,
    physical_limit: u64,
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
impl X86_64RootLoader {
    pub const fn new(physical_limit: u64) -> Self {
        Self { port: crate::u2::cr3::HwCr3, physical_limit }
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
impl RootLoader for X86_64RootLoader {
    fn current_root(&self) -> u64 {
        crate::u2::cr3::root_of(crate::u2::cr3::Cr3Port::read(&self.port))
    }

    fn load_root(&mut self, root: u64) -> Result<(), LoadError> {
        crate::u2::cr3::validate_root(root, self.physical_limit)
            .map_err(|_| LoadError::Rejected)?;
        // SAFETY: caller must provide a root whose current code, stack, data and
        // identity/direct-map aliases are valid. E3's KernelRootTemplate enforces
        // the shared U2 mapping structure before this loader is used.
        unsafe { crate::u2::cr3::Cr3Port::write(&mut self.port, root) };
        if self.current_root() == root {
            Ok(())
        } else {
            Err(LoadError::Rejected)
        }
    }
}

/// What an address space must expose to be activated.
pub trait ActivatableSpace {
    fn handle(&self) -> SpaceHandle;
    fn root(&self) -> u64;
    fn physical_limit(&self) -> u64;
    fn lifecycle(&self) -> &Lifecycle;
    fn lifecycle_mut(&mut self) -> &mut Lifecycle;
    fn tlb_generation_mut(&mut self) -> &mut TlbGeneration;
    fn is_healthy(&self) -> bool;
}

impl<F, B, T, Z, const N: usize, const M: usize, const R: usize> ActivatableSpace
    for AddressSpace<F, B, T, Z, N, M, R>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
    Z: FrameScrubber,
{
    fn handle(&self) -> SpaceHandle {
        self.handle
    }
    fn root(&self) -> u64 {
        self.vm.root_physical()
    }
    fn physical_limit(&self) -> u64 {
        self.policy.physical_limit.max(self.vm_physical_limit())
    }
    fn lifecycle(&self) -> &Lifecycle {
        &self.lifecycle
    }
    fn lifecycle_mut(&mut self) -> &mut Lifecycle {
        &mut self.lifecycle
    }
    fn tlb_generation_mut(&mut self) -> &mut TlbGeneration {
        self.vm.tlb_mut().generation_mut()
    }
    fn is_healthy(&self) -> bool {
        self.ensure_healthy().is_ok()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivationReport {
    pub root: u64,
    pub previous: Option<SpaceHandle>,
    /// The space had missed invalidations on this CPU; the root load flushed them.
    pub flush_was_required: bool,
}

pub struct ActivationManager<L: RootLoader> {
    loader: L,
    running: [Option<SpaceHandle>; MAX_CPUS],
    loaded: [u64; MAX_CPUS],
}

impl<L: RootLoader> ActivationManager<L> {
    /// `boot_root` is the root every CPU is running before any space is activated.
    pub fn new(loader: L) -> Self {
        let boot = loader.current_root();
        Self {
            loader,
            running: [None; MAX_CPUS],
            loaded: [boot; MAX_CPUS],
        }
    }
    pub fn loader(&self) -> &L {
        &self.loader
    }
    pub fn loader_mut(&mut self) -> &mut L {
        &mut self.loader
    }
    pub fn running_on(&self, cpu: u8) -> Option<SpaceHandle> {
        self.running.get(cpu as usize).copied().flatten()
    }
    pub fn is_running_anywhere(&self, h: SpaceHandle) -> bool {
        self.running.contains(&Some(h))
    }

    /// Makes `handle` the space running on `cpu`. Validation first, bookkeeping
    /// second, the load third, and the old space is released only after the load
    /// succeeded; any failure restores the previous state exactly.
    pub fn activate<S: ActivatableSpace, const N: usize>(
        &mut self,
        table: &mut SpaceTable<S, N>,
        cpu: u8,
        handle: SpaceHandle,
    ) -> Result<ActivationReport, ActivationError> {
        let slot = cpu as usize;
        if slot >= MAX_CPUS {
            return Err(ActivationError::BadCpu);
        }
        if self.running[slot] == Some(handle) {
            return Err(ActivationError::AlreadyActive);
        }
        let (root, limit, healthy, live) = {
            let s = table.get(handle)?;
            (
                s.root(),
                s.physical_limit(),
                s.is_healthy(),
                s.lifecycle().may_activate(),
            )
        };
        if !live {
            return Err(LifecycleError::NotLive.into());
        }
        if !healthy {
            return Err(ActivationError::Unhealthy);
        }
        validate_root(root, limit)?;
        let found = self.loader.current_root();
        if found != self.loaded[slot] {
            return Err(ActivationError::UnexpectedCurrentRoot {
                expected: self.loaded[slot],
                found,
            });
        }

        // Claim the new space on this CPU.
        let flush_required = {
            let s = table.get_mut(handle)?;
            let flush = s.tlb_generation_mut().activate(cpu)?;
            if let Err(e) = s.lifecycle_mut().mark_active() {
                let _ = s.tlb_generation_mut().deactivate(cpu);
                return Err(e.into());
            }
            flush
        };
        if let Err(e) = self.loader.load_root(root) {
            let s = table.get_mut(handle)?;
            let _ = s.tlb_generation_mut().deactivate(cpu);
            let _ = s.lifecycle_mut().mark_inactive();
            return Err(e.into());
        }
        let after = self.loader.current_root();
        if after != root {
            // The loader lied or something raced; keep the claim consistent with
            // what is really loaded (the old root is gone) and report it.
            self.loaded[slot] = after;
            let s = table.get_mut(handle)?;
            let _ = s.tlb_generation_mut().deactivate(cpu);
            let _ = s.lifecycle_mut().mark_inactive();
            return Err(ActivationError::LoadMismatch {
                requested: root,
                found: after,
            });
        }
        self.loaded[slot] = root;
        // The load flushed this CPU's non-global translations: it is now in sync.
        {
            let s = table.get_mut(handle)?;
            let epoch = s.tlb_generation_mut().epoch();
            s.tlb_generation_mut().complete_local(cpu, epoch)?;
        }
        let previous = self.running[slot].replace(handle);
        if let Some(old) = previous {
            if let Ok(s) = table.get_mut(old) {
                let _ = s.tlb_generation_mut().deactivate(cpu);
                let _ = s.lifecycle_mut().mark_inactive();
            }
        }
        Ok(ActivationReport {
            root,
            previous,
            flush_was_required: flush_required,
        })
    }

    /// Switches `cpu` back to `fallback_root` (the kernel's own root) and releases the
    /// space it was running.
    pub fn deactivate<S: ActivatableSpace, const N: usize>(
        &mut self,
        table: &mut SpaceTable<S, N>,
        cpu: u8,
        fallback_root: u64,
        fallback_limit: u64,
    ) -> Result<SpaceHandle, ActivationError> {
        let slot = cpu as usize;
        if slot >= MAX_CPUS {
            return Err(ActivationError::BadCpu);
        }
        let running = self.running[slot].ok_or(ActivationError::NothingActive)?;
        validate_root(fallback_root, fallback_limit)?;
        self.loader.load_root(fallback_root)?;
        let after = self.loader.current_root();
        self.loaded[slot] = after;
        if after != fallback_root {
            return Err(ActivationError::LoadMismatch {
                requested: fallback_root,
                found: after,
            });
        }
        self.running[slot] = None;
        if let Ok(s) = table.get_mut(running) {
            let _ = s.tlb_generation_mut().deactivate(cpu);
            let _ = s.lifecycle_mut().mark_inactive();
        }
        Ok(running)
    }

    /// Destroys a space that no CPU runs and invalidates its handle.
    pub fn destroy_space<
        F,
        B,
        T,
        Z,
        const N: usize,
        const M: usize,
        const R: usize,
        const S: usize,
    >(
        &mut self,
        table: &mut SpaceTable<AddressSpace<F, B, T, Z, N, M, R>, S>,
        handle: SpaceHandle,
    ) -> Result<super::DestroyReport, super::E4Error>
    where
        F: FrameSource,
        B: PageTableMemory,
        T: TlbInvalidator,
        Z: FrameScrubber,
    {
        if self.is_running_anywhere(handle) {
            return Err(ActivationError::SpaceInUse.into());
        }
        let report = table.get_mut(handle)?.destroy()?;
        table.remove(handle)?;
        Ok(report)
    }
}

#[cfg(test)]
pub(super) mod test_support {
    use super::*;

    /// Host model of CR3: records every load and can be told to refuse or to
    /// misreport.
    pub struct HostLoader {
        pub root: u64,
        pub loads: std::vec::Vec<u64>,
        pub refuse: bool,
        pub misreport: Option<u64>,
    }
    impl HostLoader {
        pub fn new(boot_root: u64) -> Self {
            Self {
                root: boot_root,
                loads: std::vec::Vec::new(),
                refuse: false,
                misreport: None,
            }
        }
    }
    impl RootLoader for HostLoader {
        fn current_root(&self) -> u64 {
            self.root
        }
        fn load_root(&mut self, root: u64) -> Result<(), LoadError> {
            if self.refuse {
                return Err(LoadError::Rejected);
            }
            self.loads.push(root);
            self.root = self.misreport.unwrap_or(root);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cr3_values_are_validated() {
        let limit = 1u64 << 36;
        assert_eq!(validate_root(0, limit), Err(RootError::Null));
        assert_eq!(validate_root(0x1008, limit), Err(RootError::Unaligned));
        assert_eq!(
            validate_root(1 << 60 | 0x1000, 1 << 62),
            Err(RootError::ReservedBits)
        );
        assert_eq!(
            validate_root(limit, limit),
            Err(RootError::BeyondPhysicalLimit)
        );
        assert_eq!(validate_root(limit - 0x1000, limit), Ok(()));
    }
}

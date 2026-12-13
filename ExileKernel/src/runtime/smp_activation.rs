//! Per-CPU address-space activation policy for the opt-in EUK VM runtime.
//!
//! This policy uses a distinct root operation for each CPU. A transition may only
//! load the root on the CPU currently executing it. Callers must serialize mutations
//! of this manager and the shared SpaceTable with the C5 TicketLock. Never hold that
//! lock across a blocking operation or IPI wait. No CR3 instruction is supplied here.

use crate::e4::{
    activation::{validate_root, ActivatableSpace, ActivationError, ActivationReport, LoadError},
    identity::{SpaceHandle, SpaceTable},
    MAX_CPUS,
};

/// Architecture adapter. load_root must touch only the executing CPU's CR3.
/// On `Err`, it must leave that CPU's current root unchanged; callers retain the
/// previous lifecycle and running-space claims on failure.
pub trait PerCpuRootLoader {
    fn executing_cpu(&self) -> u8;
    fn is_online(&self, cpu: u8) -> bool;
    fn current_root(&self, cpu: u8) -> u64;
    fn load_root(&mut self, cpu: u8, root: u64) -> Result<(), LoadError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerCpuActivationError {
    BadCpu,
    CpuOffline,
    WrongExecutingCpu { requested: u8, executing: u8 },
    InvalidBootRoot { cpu: u8, root: u64 },
    DuplicateRoots { first: SpaceHandle, second: SpaceHandle },
    ActivationCountMismatch { handle: SpaceHandle, expected: u32, actual: u32 },
    RunningRootMismatch { cpu: u8, expected: u64, actual: u64 },
    CurrentRootMismatch { cpu: u8, expected: u64, actual: u64 },
    Activation(ActivationError),
}

impl From<ActivationError> for PerCpuActivationError {
    fn from(value: ActivationError) -> Self {
        Self::Activation(value)
    }
}

pub struct PerCpuActivation<L: PerCpuRootLoader> {
    loader: L,
    running: [Option<SpaceHandle>; MAX_CPUS],
    loaded: [u64; MAX_CPUS],
    online: u8,
}

impl<L: PerCpuRootLoader> PerCpuActivation<L> {
    pub fn new(loader: L, online_mask: u8) -> Result<Self, PerCpuActivationError> {
        let mut loaded = [0u64; MAX_CPUS];
        let mut online = 0u8;

        for cpu in 0..MAX_CPUS {
            let bit = 1u8 << cpu;
            if online_mask & bit == 0 {
                continue;
            }
            if !loader.is_online(cpu as u8) {
                return Err(PerCpuActivationError::CpuOffline);
            }

            let root = loader.current_root(cpu as u8);
            if root == 0 || root & 0xfff != 0 {
                return Err(PerCpuActivationError::InvalidBootRoot {
                    cpu: cpu as u8,
                    root,
                });
            }

            loaded[cpu] = root;
            online |= bit;
        }

        if online == 0 || online != online_mask {
            return Err(PerCpuActivationError::CpuOffline);
        }

        Ok(Self {
            loader,
            running: [None; MAX_CPUS],
            loaded,
            online,
        })
    }

    pub fn loader(&self) -> &L {
        &self.loader
    }

    pub fn running_on(&self, cpu: u8) -> Option<SpaceHandle> {
        self.running.get(cpu as usize).copied().flatten()
    }

    pub const fn online_mask(&self) -> u8 {
        self.online
    }

    pub fn is_running_anywhere(&self, handle: SpaceHandle) -> bool {
        self.running.contains(&Some(handle))
    }

    pub fn activate<S: ActivatableSpace, const N: usize>(
        &mut self,
        table: &mut SpaceTable<S, N>,
        cpu: u8,
        handle: SpaceHandle,
    ) -> Result<ActivationReport, PerCpuActivationError> {
        let slot = cpu as usize;
        if slot >= MAX_CPUS {
            return Err(PerCpuActivationError::BadCpu);
        }
        if self.online & (1 << slot) == 0 || !self.loader.is_online(cpu) {
            return Err(PerCpuActivationError::CpuOffline);
        }

        let executing = self.loader.executing_cpu();
        if executing != cpu {
            return Err(PerCpuActivationError::WrongExecutingCpu {
                requested: cpu,
                executing,
            });
        }
        if self.running[slot] == Some(handle) {
            return Err(ActivationError::AlreadyActive.into());
        }

        let (root, limit, healthy, live) = {
            let space = table.get(handle).map_err(ActivationError::from)?;
            (
                space.root(),
                space.physical_limit(),
                space.is_healthy(),
                space.lifecycle().may_activate(),
            )
        };

        if !live {
            return Err(ActivationError::Lifecycle(
                crate::e4::lifecycle::LifecycleError::NotLive,
            )
            .into());
        }
        if !healthy {
            return Err(ActivationError::Unhealthy.into());
        }
        validate_root(root, limit).map_err(ActivationError::from)?;

        let found = self.loader.current_root(cpu);
        if found != self.loaded[slot] {
            return Err(ActivationError::UnexpectedCurrentRoot {
                expected: self.loaded[slot],
                found,
            }
            .into());
        }

        let flush_required = {
            let space = table.get_mut(handle).map_err(ActivationError::from)?;
            let flush = space
                .tlb_generation_mut()
                .activate(cpu)
                .map_err(ActivationError::from)?;

            if let Err(error) = space.lifecycle_mut().mark_active() {
                let _ = space.tlb_generation_mut().deactivate(cpu);
                return Err(error.into());
            }

            flush
        };

        if let Err(error) = self.loader.load_root(cpu, root) {
            let space = table.get_mut(handle).map_err(ActivationError::from)?;
            let _ = space.tlb_generation_mut().deactivate(cpu);
            let _ = space.lifecycle_mut().mark_inactive();
            return Err(ActivationError::from(error).into());
        }

        let after = self.loader.current_root(cpu);
        if after != root {
            self.loaded[slot] = after;
            let space = table.get_mut(handle).map_err(ActivationError::from)?;
            let _ = space.tlb_generation_mut().deactivate(cpu);
            let _ = space.lifecycle_mut().mark_inactive();
            return Err(ActivationError::LoadMismatch {
                requested: root,
                found: after,
            }
            .into());
        }

        self.loaded[slot] = root;
        {
            let space = table.get_mut(handle).map_err(ActivationError::from)?;
            let epoch = space.tlb_generation_mut().epoch();
            space
                .tlb_generation_mut()
                .complete_local(cpu, epoch)
                .map_err(ActivationError::from)?;
        }

        let previous = self.running[slot].replace(handle);
        if let Some(old) = previous {
            if let Ok(space) = table.get_mut(old) {
                let _ = space.tlb_generation_mut().deactivate(cpu);
                let _ = space.lifecycle_mut().mark_inactive();
            }
        }

        Ok(ActivationReport {
            root,
            previous,
            flush_was_required: flush_required,
        })
    }

    pub fn deactivate<S: ActivatableSpace, const N: usize>(
        &mut self,
        table: &mut SpaceTable<S, N>,
        cpu: u8,
        fallback_root: u64,
        fallback_limit: u64,
    ) -> Result<SpaceHandle, PerCpuActivationError> {
        let slot = cpu as usize;
        if slot >= MAX_CPUS {
            return Err(PerCpuActivationError::BadCpu);
        }
        if self.online & (1 << slot) == 0 || !self.loader.is_online(cpu) {
            return Err(PerCpuActivationError::CpuOffline);
        }

        let executing = self.loader.executing_cpu();
        if executing != cpu {
            return Err(PerCpuActivationError::WrongExecutingCpu {
                requested: cpu,
                executing,
            });
        }

        let running = self.running[slot].ok_or(ActivationError::NothingActive)?;
        validate_root(fallback_root, fallback_limit).map_err(ActivationError::from)?;

        let found = self.loader.current_root(cpu);
        if found != self.loaded[slot] {
            return Err(ActivationError::UnexpectedCurrentRoot {
                expected: self.loaded[slot],
                found,
            }
            .into());
        }

        self.loader
            .load_root(cpu, fallback_root)
            .map_err(ActivationError::from)?;

        let after = self.loader.current_root(cpu);
        self.loaded[slot] = after;
        if after != fallback_root {
            return Err(ActivationError::LoadMismatch {
                requested: fallback_root,
                found: after,
            }
            .into());
        }

        self.running[slot] = None;
        if let Ok(space) = table.get_mut(running) {
            let _ = space.tlb_generation_mut().deactivate(cpu);
            let _ = space.lifecycle_mut().mark_inactive();
        }

        Ok(running)
    }

    /// Checks the manager's recorded per-CPU ownership against the address-space table.
    ///
    /// This is a software bookkeeping audit, not a hardware query of remote CR3 values.
    /// It detects stale handles, duplicate roots, activation-reference leaks, and
    /// mismatches between each running handle and the root recorded for that CPU.
    pub fn audit<S: ActivatableSpace, const N: usize>(
        &self,
        table: &SpaceTable<S, N>,
    ) -> Result<(), PerCpuActivationError> {
        let executing = self.loader.executing_cpu() as usize;
        if executing >= MAX_CPUS || self.online & (1 << executing) == 0 {
            return Err(PerCpuActivationError::CpuOffline);
        }
        let current = self.loader.current_root(executing as u8);
        if current != self.loaded[executing] {
            return Err(PerCpuActivationError::CurrentRootMismatch {
                cpu: executing as u8,
                expected: self.loaded[executing],
                actual: current,
            });
        }

        for cpu in 0..MAX_CPUS {
            if let Some(handle) = self.running[cpu] {
                let space = table.get(handle).map_err(ActivationError::from)?;
                let expected_root = space.root();
                if self.loaded[cpu] != expected_root {
                    return Err(PerCpuActivationError::RunningRootMismatch {
                        cpu: cpu as u8,
                        expected: expected_root,
                        actual: self.loaded[cpu],
                    });
                }
                if self.online & (1 << cpu) == 0 {
                    return Err(PerCpuActivationError::CpuOffline);
                }
            }
        }

        for handle in table.handles() {
            let mut expected = 0u32;
            for running in self.running.iter() {
                if *running == Some(handle) {
                    expected = expected.saturating_add(1);
                }
            }
            let actual = table
                .get(handle)
                .map_err(ActivationError::from)?
                .lifecycle()
                .activations();
            if actual != expected {
                return Err(PerCpuActivationError::ActivationCountMismatch {
                    handle,
                    expected,
                    actual,
                });
            }

            for other in table.handles() {
                if handle.slot() < other.slot()
                    && table
                        .get(handle)
                        .map_err(ActivationError::from)?
                        .root()
                        == table
                            .get(other)
                            .map_err(ActivationError::from)?
                            .root()
                {
                    return Err(PerCpuActivationError::DuplicateRoots {
                        first: handle,
                        second: other,
                    });
                }
            }
        }
        Ok(())
    }

    /// Tears down a process address space only after every CPU has stopped running it.
    ///
    /// E4 additionally refuses destruction while lifecycle activation references or
    /// remote TLB acknowledgements remain outstanding. The handle is removed only
    /// after teardown succeeds, so a failed teardown remains addressable for recovery.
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
        table: &mut SpaceTable<crate::e4::AddressSpace<F, B, T, Z, N, M, R>, S>,
        handle: SpaceHandle,
    ) -> Result<crate::e4::DestroyReport, crate::e4::E4Error>
    where
        F: crate::e3::vm::frame_source::FrameSource,
        B: crate::e3::vm::backend::PageTableMemory,
        T: crate::e3::vm::tlb::TlbInvalidator,
        Z: crate::e4::FrameScrubber,
    {
        if self.is_running_anywhere(handle) {
            return Err(crate::e4::activation::ActivationError::SpaceInUse.into());
        }

        let report = table.get_mut(handle)?.destroy()?;
        table.remove(handle)?;
        Ok(report)
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e4::{
        identity::SpaceTable,
        lifecycle::{Lifecycle, LifecycleState},
        tlb_generation::TlbGeneration,
    };

    struct FakeLoader {
        cpu: u8,
        online: u8,
        roots: [u64; MAX_CPUS],
        reject: bool,
    }

    impl PerCpuRootLoader for FakeLoader {
        fn executing_cpu(&self) -> u8 {
            self.cpu
        }

        fn is_online(&self, cpu: u8) -> bool {
            self.online & (1 << cpu) != 0
        }

        fn current_root(&self, cpu: u8) -> u64 {
            self.roots[cpu as usize]
        }

        fn load_root(&mut self, cpu: u8, root: u64) -> Result<(), LoadError> {
            if self.reject {
                return Err(LoadError::Rejected);
            }
            self.roots[cpu as usize] = root;
            Ok(())
        }
    }

    struct Space {
        handle: SpaceHandle,
        life: Lifecycle,
        gen: TlbGeneration,
        root: u64,
    }

    impl ActivatableSpace for Space {
        fn handle(&self) -> SpaceHandle {
            self.handle
        }

        fn root(&self) -> u64 {
            self.root
        }

        fn physical_limit(&self) -> u64 {
            0x20_0000
        }

        fn lifecycle(&self) -> &Lifecycle {
            &self.life
        }

        fn lifecycle_mut(&mut self) -> &mut Lifecycle {
            &mut self.life
        }

        fn tlb_generation_mut(&mut self) -> &mut TlbGeneration {
            &mut self.gen
        }

        fn is_healthy(&self) -> bool {
            true
        }
    }

    fn table() -> (SpaceTable<Space, 4>, [SpaceHandle; 2]) {
        let mut table = SpaceTable::new();

        let first = table
            .insert_with(|handle| {
                let mut life = Lifecycle::new();
                life.transition(LifecycleState::Live).unwrap();
                Ok::<_, ()>(Space {
                    handle,
                    life,
                    gen: TlbGeneration::new(),
                    root: 0x3000,
                })
            })
            .unwrap();

        let second = table
            .insert_with(|handle| {
                let mut life = Lifecycle::new();
                life.transition(LifecycleState::Live).unwrap();
                Ok::<_, ()>(Space {
                    handle,
                    life,
                    gen: TlbGeneration::new(),
                    root: 0x4000,
                })
            })
            .unwrap();

        (table, [first, second])
    }

    fn loader(cpu: u8) -> FakeLoader {
        FakeLoader {
            cpu,
            online: 0b11,
            roots: [0x1000, 0x1000, 0, 0, 0, 0, 0, 0],
            reject: false,
        }
    }

    #[test]
    fn per_cpu_roots_and_running_spaces_are_independent() {
        let mut activation = PerCpuActivation::new(loader(0), 0b11).unwrap();
        let (mut table, [first, second]) = table();

        activation.activate(&mut table, 0, first).unwrap();
        activation.loader.cpu = 1;
        activation.activate(&mut table, 1, second).unwrap();

        assert_eq!(activation.loader.roots[0], 0x3000);
        assert_eq!(activation.loader.roots[1], 0x4000);
        assert_eq!(activation.running_on(0), Some(first));
        assert_eq!(activation.running_on(1), Some(second));
    }

    #[test]
    fn refuses_to_write_another_cpus_root() {
        let mut activation = PerCpuActivation::new(loader(0), 0b11).unwrap();
        let (mut table, [first, _]) = table();

        assert_eq!(
            activation.activate(&mut table, 1, first),
            Err(PerCpuActivationError::WrongExecutingCpu {
                requested: 1,
                executing: 0,
            })
        );
        assert_eq!(activation.loader.roots, [0x1000, 0x1000, 0, 0, 0, 0, 0, 0]);
        assert_eq!(table.get(first).unwrap().life.activations(), 0);
    }

    #[test]
    fn failed_load_rolls_back_lifecycle_and_cpu_claim() {
        let mut loader = loader(0);
        loader.reject = true;
        let mut activation = PerCpuActivation::new(loader, 0b11).unwrap();
        let (mut table, [first, _]) = table();

        assert_eq!(
            activation.activate(&mut table, 0, first),
            Err(PerCpuActivationError::Activation(ActivationError::Loader(
                LoadError::Rejected,
            )))
        );
        assert_eq!(activation.running_on(0), None);
        assert_eq!(table.get(first).unwrap().life.activations(), 0);
        assert_eq!(table.get(first).unwrap().gen.active_mask(), 0);
    }

    #[test]
    fn deactivation_only_releases_the_executing_cpu() {
        let mut activation = PerCpuActivation::new(loader(0), 0b11).unwrap();
        let (mut table, [first, second]) = table();

        activation.activate(&mut table, 0, first).unwrap();
        activation.loader.cpu = 1;
        activation.activate(&mut table, 1, second).unwrap();
        activation
            .deactivate(&mut table, 1, 0x1000, 0x20_0000)
            .unwrap();

        assert_eq!(activation.running_on(0), Some(first));
        assert_eq!(activation.running_on(1), None);
        assert_eq!(activation.loader.roots[0], 0x3000);
        assert_eq!(activation.loader.roots[1], 0x1000);
    }

    #[test]
    fn audit_tracks_running_references_and_distinct_roots() {
        let mut activation = PerCpuActivation::new(loader(0), 0b11).unwrap();
        let (mut table, [first, second]) = table();
        activation.activate(&mut table, 0, first).unwrap();
        activation.loader.cpu = 1;
        activation.activate(&mut table, 1, second).unwrap();
        assert_eq!(activation.audit(&table), Ok(()));

        table.get_mut(first).unwrap().life.mark_active().unwrap();
        assert_eq!(
            activation.audit(&table),
            Err(PerCpuActivationError::ActivationCountMismatch {
                handle: first,
                expected: 1,
                actual: 2,
            })
        );
        table.get_mut(first).unwrap().life.mark_inactive().unwrap();

        table.get_mut(second).unwrap().root = 0x3000;
        assert_eq!(
            activation.audit(&table),
            Err(PerCpuActivationError::RunningRootMismatch {
                cpu: 1,
                expected: 0x3000,
                actual: 0x4000,
            })
        );
    }

    #[test]
    fn rejects_offline_and_invalid_boot_roots() {
        let mut loader = loader(0);
        loader.online = 1;
        assert_eq!(
            PerCpuActivation::new(loader, 0b11).err(),
            Some(PerCpuActivationError::CpuOffline)
        );

        let mut loader = loader(0);
        loader.roots[1] = 0x1001;
        assert_eq!(
            PerCpuActivation::new(loader, 0b11).err(),
            Some(PerCpuActivationError::InvalidBootRoot {
                cpu: 1,
                root: 0x1001,
            })
        );
    }
}

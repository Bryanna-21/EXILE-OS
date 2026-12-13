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
    Activation(ActivationError),
}
impl From<ActivationError> for PerCpuActivationError {
    fn from(value: ActivationError) -> Self { Self::Activation(value) }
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
            if online_mask & bit == 0 { continue; }
            if !loader.is_online(cpu as u8) {
                return Err(PerCpuActivationError::CpuOffline);
            }
            let root = loader.current_root(cpu as u8);
            if root == 0 || root & 0xfff != 0 {
                return Err(PerCpuActivationError::InvalidBootRoot { cpu: cpu as u8, root });
            }
            loaded[cpu] = root;
            online |= bit;
        }
        if online == 0 || online != online_mask {
            return Err(PerCpuActivationError::CpuOffline);
        }
        Ok(Self { loader, running: [None; MAX_CPUS], loaded, online })
    }

    pub fn loader(&self) -> &L { &self.loader }
    pub fn running_on(&self, cpu: u8) -> Option<SpaceHandle> {
        self.running.get(cpu as usize).copied().flatten()
    }
    pub const fn online_mask(&self) -> u8 { self.online }
    pub fn is_running_anywhere(&self, handle: SpaceHandle) -> bool {
        self.running.contains(&Some(handle))
    }

    pub fn activate<S: ActivatableSpace, const N: usize>(
        &mut self, table: &mut SpaceTable<S, N>, cpu: u8, handle: SpaceHandle,
    ) -> Result<ActivationReport, PerCpuActivationError> {
        let slot = cpu as usize;
        if slot >= MAX_CPUS { return Err(PerCpuActivationError::BadCpu); }
        if self.online & (1 << slot) == 0 || !self.loader.is_online(cpu) {
            return Err(PerCpuActivationError::CpuOffline);
        }
        let executing = self.loader.executing_cpu();
        if executing != cpu {
            return Err(PerCpuActivationError::WrongExecutingCpu { requested: cpu, executing });
        }
        if self.running[slot] == Some(handle) {
            return Err(ActivationError::AlreadyActive.into());
        }
        let (root, limit, healthy, live) = {
            let s = table.get(handle)?;
            (s.root(), s.physical_limit(), s.is_healthy(), s.lifecycle().may_activate())
        };
        if !live {
            return Err(ActivationError::Lifecycle(
                crate::e4::lifecycle::LifecycleError::NotLive,
            ).into());
        }
        if !healthy { return Err(ActivationError::Unhealthy.into()); }
        validate_root(root, limit)?;
        let found = self.loader.current_root(cpu);
        if found != self.loaded[slot] {
            return Err(ActivationError::UnexpectedCurrentRoot {
                expected: self.loaded[slot], found,
            }.into());
        }

        let flush_required = {
            let s = table.get_mut(handle)?;
            let flush = s.tlb_generation_mut().activate(cpu)?;
            if let Err(e) = s.lifecycle_mut().mark_active() {
                let _ = s.tlb_generation_mut().deactivate(cpu);
                return Err(e.into());
            }
            flush
        };
        if let Err(e) = self.loader.load_root(cpu, root) {
            let s = table.get_mut(handle)?;
            let _ = s.tlb_generation_mut().deactivate(cpu);
            let _ = s.lifecycle_mut().mark_inactive();
            return Err(e.into());
        }
        let after = self.loader.current_root(cpu);
        if after != root {
            self.loaded[slot] = after;
            let s = table.get_mut(handle)?;
            let _ = s.tlb_generation_mut().deactivate(cpu);
            let _ = s.lifecycle_mut().mark_inactive();
            return Err(ActivationError::LoadMismatch { requested: root, found: after }.into());
        }
        self.loaded[slot] = root;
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
        Ok(ActivationReport { root, previous, flush_was_required: flush_required })
    }

    pub fn deactivate<S: ActivatableSpace, const N: usize>(
        &mut self, table: &mut SpaceTable<S, N>, cpu: u8,
        fallback_root: u64, fallback_limit: u64,
    ) -> Result<SpaceHandle, PerCpuActivationError> {
        let slot = cpu as usize;
        if slot >= MAX_CPUS { return Err(PerCpuActivationError::BadCpu); }
        if self.online & (1 << slot) == 0 || !self.loader.is_online(cpu) {
            return Err(PerCpuActivationError::CpuOffline);
        }
        let executing = self.loader.executing_cpu();
        if executing != cpu {
            return Err(PerCpuActivationError::WrongExecutingCpu { requested: cpu, executing });
        }
        let running = self.running[slot].ok_or(ActivationError::NothingActive)?;
        validate_root(fallback_root, fallback_limit)?;
        let found = self.loader.current_root(cpu);
        if found != self.loaded[slot] {
            return Err(ActivationError::UnexpectedCurrentRoot {
                expected: self.loaded[slot], found,
            }.into());
        }
        self.loader.load_root(cpu, fallback_root)?;
        let after = self.loader.current_root(cpu);
        self.loaded[slot] = after;
        if after != fallback_root {
            return Err(ActivationError::LoadMismatch { requested: fallback_root, found: after }.into());
        }
        self.running[slot] = None;
        if let Ok(s) = table.get_mut(running) {
            let _ = s.tlb_generation_mut().deactivate(cpu);
            let _ = s.lifecycle_mut().mark_inactive();
        }
        Ok(running)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e4::{identity::SpaceTable, lifecycle::{Lifecycle, LifecycleState}, tlb_generation::TlbGeneration};

    struct FakeLoader { cpu: u8, online: u8, roots: [u64; MAX_CPUS], reject: bool }
    impl PerCpuRootLoader for FakeLoader {
        fn executing_cpu(&self) -> u8 { self.cpu }
        fn is_online(&self, cpu: u8) -> bool { self.online & (1 << cpu) != 0 }
        fn current_root(&self, cpu: u8) -> u64 { self.roots[cpu as usize] }
        fn load_root(&mut self, cpu: u8, root: u64) -> Result<(), LoadError> {
            if self.reject { return Err(LoadError::Rejected); }
            self.roots[cpu as usize] = root; Ok(())
        }
    }
    struct Space { handle: SpaceHandle, life: Lifecycle, gen: TlbGeneration, root: u64 }
    impl ActivatableSpace for Space {
        fn handle(&self) -> SpaceHandle { self.handle }
        fn root(&self) -> u64 { self.root }
        fn physical_limit(&self) -> u64 { 0x20_0000 }
        fn lifecycle(&self) -> &Lifecycle { &self.life }
        fn lifecycle_mut(&mut self) -> &mut Lifecycle { &mut self.life }
        fn tlb_generation_mut(&mut self) -> &mut TlbGeneration { &mut self.gen }
        fn is_healthy(&self) -> bool { true }
    }
    fn table() -> (SpaceTable<Space, 4>, [SpaceHandle; 2]) {
        let mut t = SpaceTable::new();
        let a = t.insert_with(|h| {
            let mut life = Lifecycle::new(); life.transition(LifecycleState::Live).unwrap();
            Ok::<_, ()>(Space { handle: h, life, gen: TlbGeneration::new(), root: 0x3000 })
        }).unwrap();
        let b = t.insert_with(|h| {
            let mut life = Lifecycle::new(); life.transition(LifecycleState::Live).unwrap();
            Ok::<_, ()>(Space { handle: h, life, gen: TlbGeneration::new(), root: 0x4000 })
        }).unwrap();
        (t, [a, b])
    }
    fn loader(cpu: u8) -> FakeLoader {
        FakeLoader { cpu, online: 0b11, roots: [0x1000, 0x1000, 0, 0, 0, 0, 0, 0], reject: false }
    }

    #[test]
    fn per_cpu_roots_and_running_spaces_are_independent() {
        let mut a = PerCpuActivation::new(loader(0), 0b11).unwrap();
        let (mut t, [first, second]) = table();
        a.activate(&mut t, 0, first).unwrap();
        a.loader.cpu = 1;
        a.activate(&mut t, 1, second).unwrap();
        assert_eq!(a.loader.roots[0], 0x3000);
        assert_eq!(a.loader.roots[1], 0x4000);
        assert_eq!(a.running_on(0), Some(first));
        assert_eq!(a.running_on(1), Some(second));
    }
    #[test]
    fn refuses_to_write_another_cpus_root() {
        let mut a = PerCpuActivation::new(loader(0), 0b11).unwrap();
        let (mut t, [first, _]) = table();
        assert_eq!(a.activate(&mut t, 1, first), Err(PerCpuActivationError::WrongExecutingCpu { requested: 1, executing: 0 }));
        assert_eq!(a.loader.roots, [0x1000, 0x1000, 0, 0, 0, 0, 0, 0]);
        assert_eq!(t.get(first).unwrap().life.activations(), 0);
    }
    #[test]
    fn failed_load_rolls_back_lifecycle_and_cpu_claim() {
        let mut l = loader(0); l.reject = true;
        let mut a = PerCpuActivation::new(l, 0b11).unwrap();
        let (mut t, [first, _]) = table();
        assert_eq!(a.activate(&mut t, 0, first), Err(PerCpuActivationError::Activation(ActivationError::Loader(LoadError::Rejected))));
        assert_eq!(a.running_on(0), None);
        assert_eq!(t.get(first).unwrap().life.activations(), 0);
        assert_eq!(t.get(first).unwrap().gen.active_mask(), 0);
    }
    #[test]
    fn deactivation_only_releases_the_executing_cpu() {
        let mut a = PerCpuActivation::new(loader(0), 0b11).unwrap();
        let (mut t, [first, second]) = table();
        a.activate(&mut t, 0, first).unwrap();
        a.loader.cpu = 1; a.activate(&mut t, 1, second).unwrap();
        a.deactivate(&mut t, 1, 0x1000, 0x20_0000).unwrap();
        assert_eq!(a.running_on(0), Some(first));
        assert_eq!(a.running_on(1), None);
        assert_eq!(a.loader.roots[0], 0x3000);
        assert_eq!(a.loader.roots[1], 0x1000);
    }
    #[test]
    fn rejects_offline_and_invalid_boot_roots() {
        let mut l = loader(0); l.online = 1;
        assert_eq!(PerCpuActivation::new(l, 0b11).err(), Some(PerCpuActivationError::CpuOffline));
        let mut l = loader(0); l.roots[1] = 0x1001;
        assert_eq!(PerCpuActivation::new(l, 0b11).err(), Some(PerCpuActivationError::InvalidBootRoot { cpu: 1, root: 0x1001 }));
    }
}

//! Per-CPU address-space activation coordination for the opt-in VM runtime.
//!
//! Each CPU receives its own RootLoader and SingleCpuActivation manager. This prevents
//! one CPU's CR3 loader from being used on another CPU. The coordinator is a software
//! ownership boundary only: callers must serialize access, bring CPUs online safely,
//! and provide real inter-processor TLB shootdown before reclaiming remotely used pages.
//! It does not start APs, send IPIs, or perform hardware CR3 writes itself.
use crate::e4::{
    MAX_CPUS,
    activation::{ActivatableSpace, RootLoader},
    identity::{SpaceHandle, SpaceTable},
};

use super::address_space_activation::{RuntimeActivationError, SingleCpuActivation};

pub const SMP_RUNTIME_HARDWARE_READY: bool = false;
pub const REQUIRES_SERIALIZED_CALLER: bool = true;
pub const REQUIRES_REMOTE_TLB_SHOOTDOWN: bool = true;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmpActivationError {
    NoCpus,
    CpuCountExceedsLimit { requested: usize, maximum: usize },
    CpuOutOfRange { cpu: u8, count: usize },
    MissingCpuSlot { cpu: u8 },
    CpuAlreadyActive { cpu: u8, active: SpaceHandle },
    CpuNotActive { cpu: u8 },
    SpaceStillActive { handle: SpaceHandle },
    Activation(RuntimeActivationError),
}

/// Fixed-capacity per-CPU activation table.
///
/// The caller supplies one loader and one verified fallback kernel root per CPU.
/// Construction fails unless each loader is already running on its corresponding
/// fallback root. Mutable access serializes operations through this coordinator; a
/// production SMP caller must additionally protect it with a kernel synchronization
/// primitive and must not treat this as an IPI/TLB mechanism.
pub struct SmpActivation<L: RootLoader, const CPUS: usize> {
    cpus: [Option<SingleCpuActivation<L>>; CPUS],
    active: [Option<SpaceHandle>; CPUS],
}

impl<L: RootLoader, const CPUS: usize> SmpActivation<L, CPUS> {
    pub fn new(
        loaders: [L; CPUS],
        fallback_roots: [u64; CPUS],
        physical_limit: u64,
    ) -> Result<Self, SmpActivationError> {
        if CPUS == 0 {
            return Err(SmpActivationError::NoCpus);
        }
        if CPUS > MAX_CPUS {
            return Err(SmpActivationError::CpuCountExceedsLimit {
                requested: CPUS,
                maximum: MAX_CPUS,
            });
        }

        let mut loader_iter = loaders.into_iter();
        let mut cpus: [Option<SingleCpuActivation<L>>; CPUS] =
            core::array::from_fn(|_| None);
        let mut index = 0usize;
        while index < CPUS {
            let loader = loader_iter
                .next()
                .ok_or(SmpActivationError::MissingCpuSlot { cpu: index as u8 })?;
            let cpu = u8::try_from(index)
                .map_err(|_| SmpActivationError::CpuCountExceedsLimit {
                    requested: CPUS,
                    maximum: MAX_CPUS,
                })?;
            let activation = SingleCpuActivation::new(
                loader,
                cpu,
                fallback_roots[index],
                physical_limit,
            )
            .map_err(SmpActivationError::Activation)?;
            cpus[index] = Some(activation);
            index += 1;
        }

        Ok(Self {
            cpus,
            active: [None; CPUS],
        })
    }

    pub const fn cpu_count(&self) -> usize {
        CPUS
    }

    pub fn current_root(&self, cpu: u8) -> Result<u64, SmpActivationError> {
        Ok(self.cpu(cpu)?.loader().current_root())
    }

    pub fn fallback_root(&self, cpu: u8) -> Result<u64, SmpActivationError> {
        Ok(self.cpu(cpu)?.fallback_root())
    }

    pub fn active_space(&self, cpu: u8) -> Result<Option<SpaceHandle>, SmpActivationError> {
        self.check_cpu(cpu)?;
        Ok(self.active[cpu as usize])
    }

    pub fn active_cpu_count(&self, handle: SpaceHandle) -> usize {
        self.active.iter().filter(|entry| **entry == Some(handle)).count()
    }

    pub fn is_active_on_any_cpu(&self, handle: SpaceHandle) -> bool {
        self.active_cpu_count(handle) != 0
    }

    /// Activates a space only through the RootLoader assigned to this CPU.
    pub fn activate<S: ActivatableSpace, const N: usize>(
        &mut self,
        spaces: &mut SpaceTable<S, N>,
        cpu: u8,
        handle: SpaceHandle,
    ) -> Result<crate::e4::activation::ActivationReport, SmpActivationError> {
        self.check_cpu(cpu)?;
        if let Some(active) = self.active[cpu as usize] {
            return Err(SmpActivationError::CpuAlreadyActive { cpu, active });
        }
        let slot = self.cpu_mut(cpu)?;
        let report = slot
            .activate(spaces, cpu, handle)
            .map_err(SmpActivationError::Activation)?;
        self.active[cpu as usize] = Some(handle);
        Ok(report)
    }

    /// Returns this CPU to its own verified fallback kernel root.
    pub fn deactivate<S: ActivatableSpace, const N: usize>(
        &mut self,
        spaces: &mut SpaceTable<S, N>,
        cpu: u8,
    ) -> Result<SpaceHandle, SmpActivationError> {
        self.check_cpu(cpu)?;
        if self.active[cpu as usize].is_none() {
            return Err(SmpActivationError::CpuNotActive { cpu });
        }
        let slot = self.cpu_mut(cpu)?;
        let handle = slot
            .deactivate(spaces, cpu)
            .map_err(SmpActivationError::Activation)?;
        self.active[cpu as usize] = None;
        Ok(handle)
    }

    /// A caller may destroy a space only after every CPU has deactivated it and
    /// remote TLB invalidation has completed. This checks the local ledger only;
    /// it cannot prove that remote hardware has acknowledged a shootdown.
    pub fn ensure_inactive(&self, handle: SpaceHandle) -> Result<(), SmpActivationError> {
        if self.is_active_on_any_cpu(handle) {
            return Err(SmpActivationError::SpaceStillActive { handle });
        }
        Ok(())
    }

    fn check_cpu(&self, cpu: u8) -> Result<(), SmpActivationError> {
        if cpu as usize >= CPUS {
            return Err(SmpActivationError::CpuOutOfRange { cpu, count: CPUS });
        }
        if self.cpus[cpu as usize].is_none() {
            return Err(SmpActivationError::MissingCpuSlot { cpu });
        }
        Ok(())
    }

    fn cpu(&self, cpu: u8) -> Result<&SingleCpuActivation<L>, SmpActivationError> {
        self.check_cpu(cpu)?;
        self.cpus[cpu as usize]
            .as_ref()
            .ok_or(SmpActivationError::MissingCpuSlot { cpu })
    }

    fn cpu_mut(
        &mut self,
        cpu: u8,
    ) -> Result<&mut SingleCpuActivation<L>, SmpActivationError> {
        self.check_cpu(cpu)?;
        self.cpus[cpu as usize]
            .as_mut()
            .ok_or(SmpActivationError::MissingCpuSlot { cpu })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e4::activation::{LoadError, RootLoader};

    struct FakeLoader {
        root: u64,
    }

    impl RootLoader for FakeLoader {
        fn current_root(&self) -> u64 {
            self.root
        }

        fn load_root(&mut self, root: u64) -> Result<(), LoadError> {
            self.root = root;
            Ok(())
        }
    }

    #[test]
    fn each_cpu_keeps_its_own_root_loader_and_fallback() {
        let runtime = SmpActivation::new(
            [FakeLoader { root: 0x1000 }, FakeLoader { root: 0x3000 }],
            [0x1000, 0x3000],
            0x20_0000,
        )
        .unwrap();

        assert_eq!(runtime.cpu_count(), 2);
        assert_eq!(runtime.current_root(0), Ok(0x1000));
        assert_eq!(runtime.current_root(1), Ok(0x3000));
        assert_eq!(runtime.fallback_root(0), Ok(0x1000));
        assert_eq!(runtime.fallback_root(1), Ok(0x3000));
    }

    #[test]
    fn cpu_index_outside_configured_set_is_rejected() {
        let runtime = SmpActivation::new(
            [FakeLoader { root: 0x1000 }],
            [0x1000],
            0x20_0000,
        )
        .unwrap();

        assert_eq!(
            runtime.current_root(1),
            Err(SmpActivationError::CpuOutOfRange { cpu: 1, count: 1 })
        );
    }

    #[test]
    fn loader_not_on_its_fallback_root_is_rejected() {
        let result = SmpActivation::new(
            [FakeLoader { root: 0x2000 }, FakeLoader { root: 0x3000 }],
            [0x1000, 0x3000],
            0x20_0000,
        );

        assert!(matches!(
            result,
            Err(SmpActivationError::Activation(
                RuntimeActivationError::BootRootMismatch {
                    expected: 0x1000,
                    found: 0x2000
                }
            ))
        ));
    }

    #[test]
    fn hardware_and_remote_shootdown_claims_remain_disabled() {
        assert!(!SMP_RUNTIME_HARDWARE_READY);
        assert!(REQUIRES_SERIALIZED_CALLER);
        assert!(REQUIRES_REMOTE_TLB_SHOOTDOWN);
    }
}

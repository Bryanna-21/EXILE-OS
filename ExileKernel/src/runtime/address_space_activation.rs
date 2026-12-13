//! Single-CPU activation boundary for the F4 address-space manager.
//!
//! F4's ActivationManager tracks multiple CPU slots but owns one RootLoader. Until a
//! per-CPU loader is implemented, this wrapper deliberately permits activation only
//! on the CPU that owns that loader. It does not activate itself during boot.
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
impl crate::e4::activation::RootLoader for X86_64RootLoader {
    fn current_root(&self) -> u64 {
        crate::u2::cr3::root_of(crate::u2::cr3::Cr3Port::read(&self.port))
    }

    fn load_root(&mut self, root: u64) -> Result<(), crate::e4::activation::LoadError> {
        crate::u2::cr3::validate_root(root, self.physical_limit)
            .map_err(|_| crate::e4::activation::LoadError::Rejected)?;
        // SAFETY: the activation manager only supplies a validated address-space root.
        // The caller must install the verified U2 kernel template before activation.
        unsafe { crate::u2::cr3::Cr3Port::write(&mut self.port, root) };
        if self.current_root() == root {
            Ok(())
        } else {
            Err(crate::e4::activation::LoadError::Rejected)
        }
    }
}

use crate::e4::{
    MAX_CPUS,
    activation::{
        ActivatableSpace, ActivationError, ActivationManager, ActivationReport, RootLoader,
        validate_root,
    },
    identity::{SpaceHandle, SpaceTable},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeActivationError {
    BadCpu,
    WrongCpu { expected: u8, found: u8 },
    Root(crate::e4::activation::RootError),
    BootRootMismatch { expected: u64, found: u64 },
    Activation(ActivationError),
}

pub struct SingleCpuActivation<L: RootLoader> {
    manager: ActivationManager<L>,
    local_cpu: u8,
    fallback_root: u64,
    physical_limit: u64,
}

impl<L: RootLoader> SingleCpuActivation<L> {
    /// Creates a manager bound to the CPU executing the supplied loader.
    ///
    /// The caller must ensure the loader reads and writes the current CPU's CR3 and
    /// that fallback_root is the fully verified kernel root for that CPU.
    pub fn new(
        loader: L,
        local_cpu: u8,
        fallback_root: u64,
        physical_limit: u64,
    ) -> Result<Self, RuntimeActivationError> {
        if local_cpu as usize >= MAX_CPUS {
            return Err(RuntimeActivationError::BadCpu);
        }
        validate_root(fallback_root, physical_limit).map_err(RuntimeActivationError::Root)?;
        let found = loader.current_root();
        if found != fallback_root {
            return Err(RuntimeActivationError::BootRootMismatch {
                expected: fallback_root,
                found,
            });
        }
        Ok(Self {
            manager: ActivationManager::new(loader),
            local_cpu,
            fallback_root,
            physical_limit,
        })
    }

    pub const fn local_cpu(&self) -> u8 {
        self.local_cpu
    }

    pub const fn fallback_root(&self) -> u64 {
        self.fallback_root
    }

    pub fn loader(&self) -> &L {
        self.manager.loader()
    }

    pub fn activate<S: ActivatableSpace, const N: usize>(
        &mut self,
        spaces: &mut SpaceTable<S, N>,
        cpu: u8,
        handle: SpaceHandle,
    ) -> Result<ActivationReport, RuntimeActivationError> {
        self.require_local_cpu(cpu)?;
        self.manager
            .activate(spaces, cpu, handle)
            .map_err(RuntimeActivationError::Activation)
    }

    pub fn deactivate<S: ActivatableSpace, const N: usize>(
        &mut self,
        spaces: &mut SpaceTable<S, N>,
        cpu: u8,
    ) -> Result<SpaceHandle, RuntimeActivationError> {
        self.require_local_cpu(cpu)?;
        self.manager
            .deactivate(spaces, cpu, self.fallback_root, self.physical_limit)
            .map_err(RuntimeActivationError::Activation)
    }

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
        spaces: &mut SpaceTable<crate::e4::AddressSpace<F, B, T, Z, N, M, R>, S>,
        handle: SpaceHandle,
    ) -> Result<crate::e4::DestroyReport, crate::e4::E4Error>
    where
        F: crate::e3::vm::frame_source::FrameSource,
        B: crate::e3::vm::backend::PageTableMemory,
        T: crate::e3::vm::tlb::TlbInvalidator,
        Z: crate::e4::FrameScrubber,
    {
        self.manager.destroy_space(spaces, handle)
    }

    fn require_local_cpu(&self, cpu: u8) -> Result<(), RuntimeActivationError> {
        if cpu != self.local_cpu {
            return Err(RuntimeActivationError::WrongCpu {
                expected: self.local_cpu,
                found: cpu,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e4::{
        activation::{LoadError, RootLoader},
        lifecycle::{Lifecycle, LifecycleState},
        tlb_generation::TlbGeneration,
    };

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

    struct FakeSpace {
        handle: SpaceHandle,
        lifecycle: Lifecycle,
        generation: TlbGeneration,
        root: u64,
    }
    impl ActivatableSpace for FakeSpace {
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
            &self.lifecycle
        }
        fn lifecycle_mut(&mut self) -> &mut Lifecycle {
            &mut self.lifecycle
        }
        fn tlb_generation_mut(&mut self) -> &mut TlbGeneration {
            &mut self.generation
        }
        fn is_healthy(&self) -> bool {
            true
        }
    }

    fn spaces() -> (SpaceTable<FakeSpace, 2>, SpaceHandle) {
        let mut table = SpaceTable::<FakeSpace, 2>::new();
        let handle = table
            .insert_with(|handle| {
                let mut lifecycle = Lifecycle::new();
                lifecycle.transition(LifecycleState::Live).unwrap();
                Ok::<_, ()>(FakeSpace {
                    handle,
                    lifecycle,
                    generation: TlbGeneration::new(),
                    root: 0x2000,
                })
            })
            .unwrap();
        (table, handle)
    }

    #[test]
    fn refuses_a_cpu_other_than_the_loader_cpu() {
        let loader = FakeLoader { root: 0x1000 };
        let mut activation = SingleCpuActivation::new(loader, 0, 0x1000, 0x20_0000).unwrap();
        let (mut table, handle) = spaces();
        assert_eq!(
            activation.activate(&mut table, 1, handle),
            Err(RuntimeActivationError::WrongCpu {
                expected: 0,
                found: 1
            })
        );
        assert_eq!(activation.loader().current_root(), 0x1000);
        assert_eq!(table.get(handle).unwrap().lifecycle.activations(), 0);
    }

    #[test]
    fn activation_and_deactivation_preserve_space_lifecycle() {
        let loader = FakeLoader { root: 0x1000 };
        let mut activation = SingleCpuActivation::new(loader, 0, 0x1000, 0x20_0000).unwrap();
        let (mut table, handle) = spaces();
        let report = activation.activate(&mut table, 0, handle).unwrap();
        assert_eq!(report.root, 0x2000);
        assert_eq!(activation.loader().current_root(), 0x2000);
        assert_eq!(table.get(handle).unwrap().lifecycle.activations(), 1);
        assert_eq!(activation.deactivate(&mut table, 0), Ok(handle));
        assert_eq!(activation.loader().current_root(), 0x1000);
        assert_eq!(table.get(handle).unwrap().lifecycle.activations(), 0);
    }

    #[test]
    fn rejects_an_invalid_fallback_root() {
        let loader = FakeLoader { root: 0 };
        assert_eq!(
            SingleCpuActivation::new(loader, 0, 0, 0x20_0000).err(),
            Some(RuntimeActivationError::Root(
                crate::e4::activation::RootError::Null
            ))
        );
    }
}

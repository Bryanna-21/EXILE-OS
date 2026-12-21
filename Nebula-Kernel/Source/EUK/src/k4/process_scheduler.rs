//! Process-aware placement over the existing per-CPU dispatcher.
//!
//! D5 remains the authority for process identity and address-space lifetime. This adapter binds
//! each scheduled process thread to its D5 process id, address-space identity, and owning CPU.
//! It never migrates a started thread: the dispatcher only supports migration of
//! never-run threads. The adapter migrates the exact dispatcher handle and returns the replacement
//! CPU-qualified owner handle while preserving D5 process and address-space identity.
//!
//! The adapter is opt-in and is not wired into the fixed BSP-only K3 demo. AP execution is only
//! valid when the boot path has installed a KernelSlot on that AP, connected the D5 process owner
//! to the per-CPU thread handle, and the switch hook activates the recorded address space before
//! returning to user mode.
use crate::dispatch::{Cluster, ClusterError, GHandle};
use crate::kthread::{StackMemory, ThreadParams};
use crate::sched::WakeOutcome;
use crate::thread::{AddressSpaceId, KERNEL_ADDRESS_SPACE};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessPlacement {
    pub pid: u64,
    pub address_space: AddressSpaceId,
    /// CPUs permitted by the process policy. Must be a subset of the online/installed CPUs.
    pub allowed_cpus: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessThread {
    pid: u64,
    address_space: AddressSpaceId,
    owner: GHandle,
}

impl ProcessThread {
    pub const fn pid(self) -> u64 {
        self.pid
    }
    pub const fn address_space(self) -> AddressSpaceId {
        self.address_space
    }
    pub const fn owner(self) -> GHandle {
        self.owner
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessScheduleError {
    InvalidProcess,
    NoEligibleCpu,
    Dispatcher(ClusterError),
    AddressSpaceMismatch,
    MigrationNotPossible,
    MigrationTargetNotAllowed,
}

impl From<ClusterError> for ProcessScheduleError {
    fn from(error: ClusterError) -> Self {
        Self::Dispatcher(error)
    }
}

fn valid_mask<const C: usize>() -> u64 {
    if C >= u64::BITS as usize {
        u64::MAX
    } else {
        (1u64 << C) - 1
    }
}

fn validate_placement(placement: ProcessPlacement) -> Result<(), ProcessScheduleError> {
    if placement.pid == 0
        || placement.address_space == KERNEL_ADDRESS_SPACE
        || placement.allowed_cpus == 0
    {
        return Err(ProcessScheduleError::InvalidProcess);
    }
    Ok(())
}

/// Create a process thread on the least-loaded eligible CPU, preserving its D5 address-space
/// identity in the target dispatcher's thread record and eventual switch plan.
pub fn create_process_thread<const N: usize, M: StackMemory, const C: usize>(
    cluster: &Cluster<N, M, C>,
    online_mask: u64,
    placement: ProcessPlacement,
    params: ThreadParams,
) -> Result<ProcessThread, ProcessScheduleError> {
    validate_placement(placement)?;
    let eligible = online_mask & placement.allowed_cpus & valid_mask::<C>();
    let cpu = cluster
        .least_loaded(eligible)
        .ok_or(ProcessScheduleError::NoEligibleCpu)?;
    let owner = cluster.create_in_space_on(cpu, params, placement.address_space)?;
    Ok(ProcessThread {
        pid: placement.pid,
        address_space: placement.address_space,
        owner,
    })
}

/// Move a never-run process thread to another eligible CPU and return its replacement owner.
///
/// D5 identity and address-space ownership remain unchanged; only the CPU-qualified dispatcher
/// handle is replaced. Started threads are deliberately rejected by the lower-level dispatcher.
pub fn migrate_process_thread<const N: usize, M: StackMemory, const C: usize>(
    cluster: &Cluster<N, M, C>,
    placement: ProcessPlacement,
    thread: ProcessThread,
    destination_cpu: usize,
) -> Result<ProcessThread, ProcessScheduleError> {
    validate_placement(placement)?;
    validate_process_identity(thread.pid, thread.address_space)?;
    if placement.pid != thread.pid || placement.address_space != thread.address_space {
        return Err(ProcessScheduleError::AddressSpaceMismatch);
    }
    if destination_cpu >= C
        || placement.allowed_cpus & (1u64.checked_shl(destination_cpu as u32).unwrap_or(0)) == 0
    {
        return Err(ProcessScheduleError::MigrationTargetNotAllowed);
    }
    if destination_cpu == thread.owner.cpu {
        return Err(ProcessScheduleError::MigrationNotPossible);
    }
    let owner = cluster
        .migrate_unstarted_handle(thread.owner.cpu, destination_cpu, Some(thread.owner.handle))?
        .ok_or(ProcessScheduleError::MigrationNotPossible)?;
    Ok(ProcessThread { owner, ..thread })
}

/// Wake a process thread through its recorded owner. The dispatcher routes remote wakeups to the
/// owning CPU; this function refuses corrupted/empty process bindings.
pub fn wake_process_thread<const N: usize, M: StackMemory, const C: usize>(
    cluster: &Cluster<N, M, C>,
    thread: ProcessThread,
) -> Result<WakeOutcome, ProcessScheduleError> {
    validate_process_identity(thread.pid, thread.address_space)?;
    match cluster.wake_in_space(thread.owner, thread.address_space) {
        Ok(outcome) => Ok(outcome),
        Err(ClusterError::AddressSpaceMismatch) => Err(ProcessScheduleError::AddressSpaceMismatch),
        Err(error) => Err(ProcessScheduleError::Dispatcher(error)),
    }
}

/// Reject empty or kernel-space process identities before touching a CPU scheduler.
fn validate_process_identity(
    pid: u64,
    address_space: AddressSpaceId,
) -> Result<(), ProcessScheduleError> {
    if pid == 0 || address_space == KERNEL_ADDRESS_SPACE {
        return Err(ProcessScheduleError::InvalidProcess);
    }
    Ok(())
}

/// Report the CPU selected for a new process thread without creating it.
pub fn select_process_cpu<const N: usize, M: StackMemory, const C: usize>(
    cluster: &Cluster<N, M, C>,
    online_mask: u64,
    placement: ProcessPlacement,
) -> Result<usize, ProcessScheduleError> {
    validate_placement(placement)?;
    cluster
        .least_loaded(online_mask & placement.allowed_cpus & valid_mask::<C>())
        .ok_or(ProcessScheduleError::NoEligibleCpu)
}

#[cfg(all(test, not(euk_k4_policy_harness)))]
mod tests {
    use super::*;

    use crate::dispatch::{Cluster, Kernel};
    use crate::kstack::{GUARD_BYTES, StackPool};
    use crate::kthread::{Config, StackMemory};
    use crate::thread::Priority;
    use std::vec::Vec;

    const BASE: u64 = 0x20_0000;
    const STACK: u64 = 16 * 1024;
    const SLOT: u64 = STACK + GUARD_BYTES;
    const ENTRY: u64 = 0x10_2000;

    struct Mem(Vec<u8>);
    impl StackMemory for Mem {
        fn write(&mut self, addr: u64, data: &[u8]) -> Result<(), crate::kthread::MemError> {
            let start = addr.checked_sub(BASE).ok_or(crate::kthread::MemError)? as usize;
            let end = start
                .checked_add(data.len())
                .ok_or(crate::kthread::MemError)?;
            self.0
                .get_mut(start..end)
                .ok_or(crate::kthread::MemError)?
                .copy_from_slice(data);
            Ok(())
        }
        fn zero(&mut self, addr: u64, len: u64) -> Result<(), crate::kthread::MemError> {
            let start = addr.checked_sub(BASE).ok_or(crate::kthread::MemError)? as usize;
            let end = start
                .checked_add(len as usize)
                .ok_or(crate::kthread::MemError)?;
            self.0
                .get_mut(start..end)
                .ok_or(crate::kthread::MemError)?
                .fill(0);
            Ok(())
        }
    }

    fn cluster() -> Cluster<8, Mem, 2> {
        let cluster = Cluster::new();
        for cpu in 0..2 {
            let pool = StackPool::new(BASE, 8 * SLOT, STACK, 1 << 30).unwrap();
            let kernel = Kernel::new(
                Config {
                    text_start: 0x10_0000,
                    text_end: 0x11_0000,
                    trampoline: 0x10_0100,
                },
                pool,
                Mem(vec![0xAA; (8 * SLOT) as usize]),
            )
            .unwrap();
            cluster.install(cpu, kernel).unwrap();
            cluster
                .slot(cpu)
                .unwrap()
                .with(|kernel| kernel.create_idle(ENTRY, 0).unwrap());
        }
        cluster
    }

    fn params() -> ThreadParams {
        ThreadParams {
            entry: ENTRY,
            arg: 0,
            priority: Priority::new(3).unwrap(),
        }
    }

    #[test]
    fn migration_updates_only_the_requested_process_owner() {
        let cluster = cluster();
        let placement = ProcessPlacement {
            pid: 41,
            address_space: 0x41,
            allowed_cpus: 0b11,
        };
        let requested = create_process_thread(&cluster, 0b01, placement, params()).unwrap();
        let unrelated_placement = ProcessPlacement {
            pid: 42,
            address_space: 0x42,
            allowed_cpus: 0b11,
        };
        let unrelated =
            create_process_thread(&cluster, 0b01, unrelated_placement, params()).unwrap();

        let moved = migrate_process_thread(&cluster, placement, requested, 1).unwrap();
        assert_eq!(moved.pid(), 41);
        assert_eq!(moved.address_space(), 0x41);
        assert_eq!(moved.owner().cpu, 1);
        assert_eq!(cluster.address_space_of(moved.owner()), Ok(0x41));
        assert_eq!(unrelated.owner().cpu, 0);
        assert_eq!(cluster.address_space_of(unrelated.owner()), Ok(0x42));
        assert_eq!(cluster.load(0), Some(1));
        assert_eq!(cluster.load(1), Some(1));
    }

    #[test]
    fn migration_rejects_mismatched_identity_and_disallowed_cpu() {
        let cluster = cluster();
        let placement = ProcessPlacement {
            pid: 51,
            address_space: 0x51,
            allowed_cpus: 0b01,
        };
        let thread = create_process_thread(&cluster, 0b01, placement, params()).unwrap();
        assert_eq!(
            migrate_process_thread(
                &cluster,
                ProcessPlacement {
                    pid: 52,
                    ..placement
                },
                thread,
                1
            ),
            Err(ProcessScheduleError::AddressSpaceMismatch)
        );
        assert_eq!(
            migrate_process_thread(&cluster, placement, thread, 1),
            Err(ProcessScheduleError::MigrationTargetNotAllowed)
        );
        assert_eq!(thread.owner().cpu, 0);
        assert_eq!(cluster.address_space_of(thread.owner()), Ok(0x51));
    }

    #[test]
    fn migration_rejects_started_thread_without_substituting_another() {
        let cluster = cluster();
        let placement = ProcessPlacement {
            pid: 61,
            address_space: 0x61,
            allowed_cpus: 0b11,
        };
        let thread = create_process_thread(&cluster, 0b01, placement, params()).unwrap();
        cluster.slot(0).unwrap().with(|kernel| {
            let _ = kernel.sched_mut().schedule();
        });
        assert_eq!(
            migrate_process_thread(&cluster, placement, thread, 1),
            Err(ProcessScheduleError::MigrationNotPossible)
        );
        assert_eq!(thread.owner().cpu, 0);
        assert_eq!(cluster.address_space_of(thread.owner()), Ok(0x61));
    }

    #[test]
    fn process_policy_rejects_zero_pid_kernel_space_and_empty_affinity() {
        let valid = ProcessPlacement {
            pid: 7,
            address_space: 3,
            allowed_cpus: 0b11,
        };
        assert_eq!(validate_placement(valid), Ok(()));
        assert_eq!(
            validate_placement(ProcessPlacement { pid: 0, ..valid }),
            Err(ProcessScheduleError::InvalidProcess)
        );
        assert_eq!(
            validate_placement(ProcessPlacement {
                address_space: KERNEL_ADDRESS_SPACE,
                ..valid
            }),
            Err(ProcessScheduleError::InvalidProcess)
        );
        assert_eq!(
            validate_placement(ProcessPlacement {
                allowed_cpus: 0,
                ..valid
            }),
            Err(ProcessScheduleError::InvalidProcess)
        );
    }

    #[test]
    fn process_identity_rejects_empty_pid_and_kernel_address_space() {
        assert_eq!(validate_process_identity(7, 3), Ok(()));
        assert_eq!(
            validate_process_identity(0, 3),
            Err(ProcessScheduleError::InvalidProcess)
        );
        assert_eq!(
            validate_process_identity(7, KERNEL_ADDRESS_SPACE),
            Err(ProcessScheduleError::InvalidProcess)
        );
    }

    #[test]
    fn cpu_mask_is_bounded_to_installed_slots() {
        assert_eq!(valid_mask::<1>(), 1);
        assert_eq!(valid_mask::<4>(), 0b1111);
        assert_eq!(valid_mask::<64>(), u64::MAX);
    }
}

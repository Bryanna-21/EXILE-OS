//! K4 names the existing SMP CPU lifecycle without duplicating AP state machines.
pub use crate::smp::cpu_local::{self, CpuLocal, CpuState};
pub use crate::smp::startup::{
    self, Platform, Report, StartError, Timeouts, ap_checkin, region_available, start_all, start_ap,
};
pub use crate::smp::topology::{self, Topology};

use crate::dispatch::Cluster;
use crate::k4::cpu_offline::{self, OfflineBackend, OfflineError, OfflinePhase, OfflineSnapshot};
use crate::kthread::StackMemory;
use crate::smp::SmpError;
use crate::smp::ipi::{self, IpiKind, IpiSender};

/// Concrete offline adapter over the authoritative per-CPU dispatcher and SMP tables.
/// The supplied kernel CR3 must be the root used by idle/kernel execution on every AP.
pub struct OfflineAdapter<'a, const N: usize, M: StackMemory, const C: usize, S: IpiSender> {
    cluster: &'a Cluster<N, M, C>,
    sender: &'a mut S,
    kernel_cr3: u64,
}

impl<'a, const N: usize, M: StackMemory, const C: usize, S: IpiSender>
    OfflineAdapter<'a, N, M, C, S>
{
    pub fn new(cluster: &'a Cluster<N, M, C>, sender: &'a mut S, kernel_cr3: u64) -> Self {
        Self {
            cluster,
            sender,
            kernel_cr3,
        }
    }
}

impl<const N: usize, M: StackMemory, const C: usize, S: IpiSender> OfflineBackend
    for OfflineAdapter<'_, N, M, C, S>
{
    type Error = SmpError;

    fn snapshot(&self, cpu: u32) -> Result<OfflineSnapshot, Self::Error> {
        let slot = cpu_local::cpu(cpu).ok_or(SmpError::BadCpu)?;
        let phase = match slot.state() {
            CpuState::Online => OfflinePhase::Online,
            CpuState::Draining => OfflinePhase::Draining,
            CpuState::StopRequested => OfflinePhase::StopRequested,
            CpuState::Stopped => OfflinePhase::Stopped,
            _ => return Err(SmpError::InvalidState),
        };
        let scheduler_load = self.cluster.load(cpu as usize).ok_or(SmpError::BadCpu)?;
        let live_threads = self
            .cluster
            .live_threads(cpu as usize)
            .ok_or(SmpError::BadCpu)?;
        Ok(OfflineSnapshot {
            cpu,
            bsp: 0,
            phase,
            scheduler_load,
            live_threads,
            current_thread: slot
                .current_thread
                .load(core::sync::atomic::Ordering::Acquire),
            active_cr3: slot.active_cr3(),
            kernel_cr3: self.kernel_cr3,
            active_space: slot.active_space(),
            active_process: slot.active_process(),
            active_pid: slot.active_pid(),
            irq_depth: slot.irq_depth.load(core::sync::atomic::Ordering::Acquire),
            preempt_count: slot
                .preempt_count
                .load(core::sync::atomic::Ordering::Acquire),
        })
    }

    fn transition(&mut self, cpu: u32, from: OfflinePhase, to: OfflinePhase) -> bool {
        let Some(slot) = cpu_local::cpu(cpu) else {
            return false;
        };
        let map = |phase| match phase {
            OfflinePhase::Online => CpuState::Online,
            OfflinePhase::Draining => CpuState::Draining,
            OfflinePhase::StopRequested => CpuState::StopRequested,
            OfflinePhase::Stopped => CpuState::Stopped,
        };
        if from == OfflinePhase::Online && to == OfflinePhase::Draining {
            if self.cluster.begin_drain(cpu as usize).is_err() {
                return false;
            }
            if slot.transition(map(from), map(to)) {
                return true;
            }
            self.cluster.end_drain(cpu as usize);
            return false;
        }
        if from == OfflinePhase::Draining && to == OfflinePhase::Online {
            let changed = slot.transition(map(from), map(to));
            if changed {
                self.cluster.end_drain(cpu as usize);
            }
            return changed;
        }
        slot.transition(map(from), map(to))
    }

    fn send_stop(&mut self, cpu: u32) -> Result<(), Self::Error> {
        ipi::send(self.sender, IpiKind::Stop, cpu)
    }

    fn wait_stopped(&self, cpu: u32, spin_limit: u64) -> bool {
        let Some(slot) = cpu_local::cpu(cpu) else {
            return false;
        };
        for _ in 0..spin_limit {
            if slot.state() == CpuState::Stopped {
                return true;
            }
            core::hint::spin_loop();
        }
        slot.state() == CpuState::Stopped
    }
}

/// Stop a quiescent AP. A timeout or ambiguous IPI error leaves it outside the online mask.
pub fn stop_idle_ap<const N: usize, M: StackMemory, const C: usize, S: IpiSender>(
    cluster: &Cluster<N, M, C>,
    sender: &mut S,
    cpu: u32,
    kernel_cr3: u64,
    spin_limit: u64,
) -> Result<(), OfflineError<SmpError>> {
    let mut backend = OfflineAdapter::new(cluster, sender, kernel_cr3);
    cpu_offline::offline_cpu(&mut backend, cpu, spin_limit)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryError {
    BadCpu,
    NotStopped,
    SchedulerNotIdle,
    ActiveContext,
    Start(StartError),
}

/// Restart a stopped AP. Scheduler publication remains closed until AP check-in succeeds.
pub fn restart_stopped_ap<const N: usize, M: StackMemory, const C: usize, P: Platform>(
    cluster: &Cluster<N, M, C>,
    platform: &mut P,
    cpu: u32,
    kernel_cr3: u64,
    timeouts: &Timeouts,
) -> Result<(), RecoveryError> {
    if cpu == 0 {
        return Err(RecoveryError::BadCpu);
    }
    let slot = cpu_local::cpu(cpu).ok_or(RecoveryError::BadCpu)?;
    if slot.state() != CpuState::Stopped || slot.id() != cpu {
        return Err(RecoveryError::NotStopped);
    }
    let scheduler_slot = cluster.slot(cpu as usize).ok_or(RecoveryError::BadCpu)?;
    if scheduler_slot.accepts_work()
        || cluster.load(cpu as usize) != Some(0)
        || cluster.live_threads(cpu as usize) != Some(1)
    {
        return Err(RecoveryError::SchedulerNotIdle);
    }
    if kernel_cr3 == 0
        || slot.active_cr3() != kernel_cr3
        || slot
            .current_thread
            .load(core::sync::atomic::Ordering::Acquire)
            != 0
        || slot.active_space() != 0
        || slot.active_process() != 0
        || slot.active_pid() != 0
        || slot.irq_depth.load(core::sync::atomic::Ordering::Acquire) != 0
        || slot
            .preempt_count
            .load(core::sync::atomic::Ordering::Acquire)
            != 0
    {
        return Err(RecoveryError::ActiveContext);
    }
    let apic_id = slot.apic();
    startup::start_ap(platform, cpu, apic_id, timeouts).map_err(RecoveryError::Start)?;
    if slot.state() != CpuState::Online {
        return Err(RecoveryError::Start(StartError::BadState));
    }
    if slot.active_cr3() != kernel_cr3 {
        let _ = slot.transition(CpuState::Online, CpuState::Failed);
        return Err(RecoveryError::Start(StartError::BadState));
    }
    cluster.end_drain(cpu as usize);
    Ok(())
}

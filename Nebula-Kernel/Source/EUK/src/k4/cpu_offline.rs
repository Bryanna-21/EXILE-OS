//! Fail-closed AP offline protocol over the existing SMP/dispatcher owners.
//!
//! A CPU is removed from placement before its stop IPI is sent. The scheduler slot
//! closes the wake/create race: once draining starts, all cross-CPU publication into
//! that slot is rejected while holding the same lock used by wake and creation.
//! An IPI send error is delivery-uncertain, so the CPU remains StopRequested.
use core::fmt::Debug;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfflinePhase {
    Online,
    Draining,
    StopRequested,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfflineSnapshot {
    pub cpu: u32,
    pub bsp: u32,
    pub phase: OfflinePhase,
    /// Runnable non-idle threads, including the current non-idle thread.
    pub scheduler_load: usize,
    /// Live scheduler records, including blocked threads and the idle thread.
    pub live_threads: usize,
    pub current_thread: u64,
    pub active_cr3: u64,
    pub kernel_cr3: u64,
    pub active_space: usize,
    pub active_process: u8,
    pub active_pid: u64,
    pub irq_depth: u32,
    pub preempt_count: u32,
}

pub trait OfflineBackend {
    type Error: Debug;

    fn snapshot(&self, cpu: u32) -> Result<OfflineSnapshot, Self::Error>;
    fn transition(&mut self, cpu: u32, from: OfflinePhase, to: OfflinePhase) -> bool;
    fn send_stop(&mut self, cpu: u32) -> Result<(), Self::Error>;
    fn wait_stopped(&self, cpu: u32, spin_limit: u64) -> bool;
}

#[derive(Debug, PartialEq, Eq)]
pub enum OfflineError<E: Debug> {
    Backend(E),
    BootstrapProcessor,
    InvalidState,
    SchedulerBusy,
    AddressSpaceActive,
    ProcessActive,
    InterruptContextActive,
    TransitionRace,
    /// An IPI transport error can race with delivery; keep the CPU offline.
    StopDeliveryUncertain(E),
    /// Keep StopRequested: a late stop IPI may still be delivered.
    Timeout,
}

fn validate<E: Debug>(
    snapshot: OfflineSnapshot,
    expected: OfflinePhase,
) -> Result<(), OfflineError<E>> {
    if snapshot.cpu == snapshot.bsp {
        return Err(OfflineError::BootstrapProcessor);
    }
    if snapshot.phase != expected {
        return Err(OfflineError::InvalidState);
    }
    if snapshot.scheduler_load != 0 || snapshot.live_threads != 1 || snapshot.current_thread != 0 {
        return Err(OfflineError::SchedulerBusy);
    }
    if snapshot.kernel_cr3 == 0
        || snapshot.active_cr3 != snapshot.kernel_cr3
        || snapshot.active_space != 0
    {
        return Err(OfflineError::AddressSpaceActive);
    }
    if snapshot.active_process != 0 || snapshot.active_pid != 0 {
        return Err(OfflineError::ProcessActive);
    }
    if snapshot.irq_depth != 0 || snapshot.preempt_count != 0 {
        return Err(OfflineError::InterruptContextActive);
    }
    Ok(())
}

/// Stop an idle AP only after proving that its scheduler, process, address-space and
/// interrupt state are quiescent. The spin limit bounds acknowledgement waiting.
pub fn offline_cpu<B: OfflineBackend>(
    backend: &mut B,
    cpu: u32,
    spin_limit: u64,
) -> Result<(), OfflineError<B::Error>> {
    let first = backend.snapshot(cpu).map_err(OfflineError::Backend)?;
    validate(first, OfflinePhase::Online)?;

    if !backend.transition(cpu, OfflinePhase::Online, OfflinePhase::Draining) {
        return Err(OfflineError::TransitionRace);
    }

    // Draining removes the CPU from placement and closes scheduler publication.
    // Re-read safety predicates after that serialized transition.
    let second = match backend.snapshot(cpu) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            let _ = backend.transition(cpu, OfflinePhase::Draining, OfflinePhase::Online);
            return Err(OfflineError::Backend(error));
        }
    };
    if let Err(error) = validate(second, OfflinePhase::Draining) {
        let _ = backend.transition(cpu, OfflinePhase::Draining, OfflinePhase::Online);
        return Err(error);
    }

    if !backend.transition(cpu, OfflinePhase::Draining, OfflinePhase::StopRequested) {
        return Err(OfflineError::TransitionRace);
    }
    if let Err(error) = backend.send_stop(cpu) {
        // Do not roll back: an IPI transport error can race with actual delivery.
        return Err(OfflineError::StopDeliveryUncertain(error));
    }
    if !backend.wait_stopped(cpu, spin_limit) {
        return Err(OfflineError::Timeout);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum MockError {
        Transport,
    }

    struct Mock {
        state: OfflineSnapshot,
        stop_error: bool,
        acknowledge: bool,
        sent: bool,
    }

    impl Mock {
        fn idle() -> Self {
            Self {
                state: OfflineSnapshot {
                    cpu: 1,
                    bsp: 0,
                    phase: OfflinePhase::Online,
                    scheduler_load: 0,
                    live_threads: 1,
                    current_thread: 0,
                    active_cr3: 0x1000,
                    kernel_cr3: 0x1000,
                    active_space: 0,
                    active_process: 0,
                    active_pid: 0,
                    irq_depth: 0,
                    preempt_count: 0,
                },
                stop_error: false,
                acknowledge: true,
                sent: false,
            }
        }
    }

    impl OfflineBackend for Mock {
        type Error = MockError;

        fn snapshot(&self, cpu: u32) -> Result<OfflineSnapshot, Self::Error> {
            assert_eq!(cpu, self.state.cpu);
            Ok(self.state)
        }

        fn transition(&mut self, cpu: u32, from: OfflinePhase, to: OfflinePhase) -> bool {
            if cpu != self.state.cpu || self.state.phase != from {
                return false;
            }
            self.state.phase = to;
            true
        }

        fn send_stop(&mut self, _cpu: u32) -> Result<(), Self::Error> {
            self.sent = true;
            if self.stop_error {
                return Err(MockError::Transport);
            }
            if self.acknowledge {
                self.state.phase = OfflinePhase::Stopped;
            }
            Ok(())
        }

        fn wait_stopped(&self, _cpu: u32, _spin_limit: u64) -> bool {
            self.state.phase == OfflinePhase::Stopped
        }
    }

    #[test]
    fn idle_ap_is_removed_from_placement_before_stop_and_acknowledged() {
        let mut mock = Mock::idle();
        assert_eq!(offline_cpu(&mut mock, 1, 10), Ok(()));
        assert!(mock.sent);
        assert_eq!(mock.state.phase, OfflinePhase::Stopped);
    }

    #[test]
    fn bsp_and_busy_or_live_process_cpus_are_never_stopped() {
        let mut bsp = Mock::idle();
        bsp.state.cpu = 0;
        assert!(matches!(
            offline_cpu(&mut bsp, 0, 10),
            Err(OfflineError::BootstrapProcessor)
        ));
        assert!(!bsp.sent);

        let mut busy = Mock::idle();
        busy.state.scheduler_load = 1;
        assert!(matches!(
            offline_cpu(&mut busy, 1, 10),
            Err(OfflineError::SchedulerBusy)
        ));
        assert!(!busy.sent);

        let mut process = Mock::idle();
        process.state.active_process = 1;
        process.state.active_pid = 42;
        assert!(matches!(
            offline_cpu(&mut process, 1, 10),
            Err(OfflineError::ProcessActive)
        ));
        assert!(!process.sent);
    }

    #[test]
    fn non_kernel_cr3_or_interrupt_context_blocks_offline() {
        let mut address_space = Mock::idle();
        address_space.state.active_cr3 = 0x2000;
        assert!(matches!(
            offline_cpu(&mut address_space, 1, 10),
            Err(OfflineError::AddressSpaceActive)
        ));

        let mut interrupt = Mock::idle();
        interrupt.state.irq_depth = 1;
        assert!(matches!(
            offline_cpu(&mut interrupt, 1, 10),
            Err(OfflineError::InterruptContextActive)
        ));

        let mut running = Mock::idle();
        running.state.current_thread = 99;
        assert!(matches!(
            offline_cpu(&mut running, 1, 10),
            Err(OfflineError::SchedulerBusy)
        ));
    }

    #[test]
    fn stop_delivery_error_and_timeout_never_republish_cpu_online() {
        let mut uncertain = Mock::idle();
        uncertain.stop_error = true;
        assert!(matches!(
            offline_cpu(&mut uncertain, 1, 10),
            Err(OfflineError::StopDeliveryUncertain(MockError::Transport))
        ));
        assert_eq!(uncertain.state.phase, OfflinePhase::StopRequested);

        let mut timeout = Mock::idle();
        timeout.acknowledge = false;
        assert_eq!(offline_cpu(&mut timeout, 1, 10), Err(OfflineError::Timeout));
        assert_eq!(timeout.state.phase, OfflinePhase::StopRequested);
    }
}

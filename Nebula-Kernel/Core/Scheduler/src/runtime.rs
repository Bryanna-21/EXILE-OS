//! Two-phase scheduler/runtime hand-off for Nebula.
//!
//! The EUK scheduler owns thread lifecycle and policy, but deliberately does
//! not own CPU contexts or kernel stacks. The architecture runtime must:
//! 1. call `plan_switch` with interrupts/locking governed by its own contract;
//! 2. switch from `plan.prev` to `plan.next` using the architecture backend;
//! 3. call `complete_switch(plan)` on the newly resumed execution context.
//!
//! Completion is intentionally separate from selection. Until completion,
//! the outgoing thread remains marked on-CPU and cannot be reaped. This module
//! does not perform assembly switching and is not itself a boot-runtime adapter.

use crate::sched::{BlockOutcome, Scheduler, SleepOutcome, Switch, WakeOutcome};
use crate::thread::{BlockReason, Error as PolicyError, Handle, Priority, Thread};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeError {
    Policy(PolicyError),
    SwitchPending,
    StaleCompletion,
    TokenExhausted,
}

impl From<PolicyError> for RuntimeError {
    fn from(error: PolicyError) -> Self {
        Self::Policy(error)
    }
}

/// Immutable instruction for the architecture layer to perform one switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DispatchPlan {
    sequence: u64,
    pub prev: Option<Handle>,
    pub next: Handle,
    pub switched: bool,
}

impl DispatchPlan {
    pub const fn sequence(self) -> u64 {
        self.sequence
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingSwitch {
    sequence: u64,
    prev: Option<Handle>,
    next: Handle,
}

/// Owns the canonical EUK scheduling policy and serializes its hand-off to
/// an external architecture context-switch implementation.
pub struct SchedulerRuntime<const N: usize> {
    policy: Scheduler<N>,
    next_sequence: u64,
    pending: Option<PendingSwitch>,
}

impl<const N: usize> Default for SchedulerRuntime<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> SchedulerRuntime<N> {
    pub fn new() -> Self {
        Self {
            policy: Scheduler::new(),
            next_sequence: 1,
            pending: None,
        }
    }

    pub fn init_idle(&mut self, entry: usize, arg: usize) -> Result<Handle, RuntimeError> {
        Ok(self.policy.init_idle(entry, arg)?)
    }

    pub fn spawn(
        &mut self,
        priority: Priority,
        entry: usize,
        arg: usize,
    ) -> Result<Handle, RuntimeError> {
        Ok(self.policy.spawn(priority, entry, arg)?)
    }

    /// Select the next thread. The caller must perform the actual CPU context
    /// switch and then complete this exact plan on the resumed stack.
    pub fn plan_switch(&mut self) -> Result<DispatchPlan, RuntimeError> {
        if self.pending.is_some() {
            return Err(RuntimeError::SwitchPending);
        }
        let next_sequence = self
            .next_sequence
            .checked_add(1)
            .ok_or(RuntimeError::TokenExhausted)?;
        let Switch { prev, next } = self.policy.schedule()?;
        let switched = prev != Some(next);
        let sequence = self.next_sequence;
        self.next_sequence = next_sequence;

        if switched {
            self.pending = Some(PendingSwitch {
                sequence,
                prev,
                next,
            });
        }

        Ok(DispatchPlan {
            sequence,
            prev,
            next,
            switched,
        })
    }

    /// Complete the hand-off currently published for this CPU.
    ///
    /// The architecture layer calls this on the newly resumed stack immediately
    /// after the low-level switch returns. It deliberately takes no plan token:
    /// a resumed thread cannot rely on the token stored in its own suspended
    /// call frame, because the switch it is completing was initiated by another
    /// execution context. The single-CPU pending record is the authoritative token.
    pub fn complete_current_switch(&mut self) -> Result<DispatchPlan, RuntimeError> {
        let pending = self.pending.ok_or(RuntimeError::StaleCompletion)?;
        if self.policy.current() != Some(pending.next) {
            return Err(RuntimeError::StaleCompletion);
        }
        if let Some(prev) = pending.prev {
            self.policy.switch_complete(prev)?;
        }
        self.pending = None;
        Ok(DispatchPlan {
            sequence: pending.sequence,
            prev: pending.prev,
            next: pending.next,
            switched: true,
        })
    }

    /// Token-checked completion for callers that carry the dispatch plan
    /// through a platform-specific trampoline.
    pub fn complete_switch(&mut self, plan: DispatchPlan) -> Result<(), RuntimeError> {
        if !plan.switched {
            if plan.prev == Some(plan.next) && self.pending.is_none() {
                return Ok(());
            }
            return Err(RuntimeError::StaleCompletion);
        }

        let expected = PendingSwitch {
            sequence: plan.sequence,
            prev: plan.prev,
            next: plan.next,
        };
        if self.pending != Some(expected) || self.policy.current() != Some(plan.next) {
            return Err(RuntimeError::StaleCompletion);
        }

        if let Some(prev) = plan.prev {
            self.policy.switch_complete(prev)?;
        }
        self.pending = None;
        Ok(())
    }

    pub fn tick(&mut self) -> bool {
        self.policy.tick()
    }

    pub fn need_resched(&self) -> bool {
        self.policy.need_resched()
    }

    pub fn current(&self) -> Option<Handle> {
        self.policy.current()
    }

    pub fn block_current(&mut self, reason: BlockReason) -> Result<BlockOutcome, RuntimeError> {
        Ok(self.policy.block_current(reason)?)
    }

    pub fn block_current_until(
        &mut self,
        reason: BlockReason,
        ticks: u64,
    ) -> Result<BlockOutcome, RuntimeError> {
        Ok(self.policy.block_current_until(reason, ticks)?)
    }
    pub fn sleep_current(&mut self, ticks: u64) -> Result<SleepOutcome, RuntimeError> {
        Ok(self.policy.sleep_current(ticks)?)
    }

    pub fn terminate_current(&mut self, status: i32) -> Result<(), RuntimeError> {
        Ok(self.policy.terminate_current(status)?)
    }

    pub fn wake(&mut self, handle: Handle) -> Result<WakeOutcome, RuntimeError> {
        Ok(self.policy.wake(handle)?)
    }

    pub fn kill(&mut self, handle: Handle, status: i32) -> Result<(), RuntimeError> {
        Ok(self.policy.kill(handle, status)?)
    }

    pub fn set_priority(&mut self, handle: Handle, priority: Priority) -> Result<(), RuntimeError> {
        Ok(self.policy.set_priority(handle, priority)?)
    }

    /// Reaping is forbidden until the architecture layer completes any
    /// outstanding switch and the policy confirms the target is off-CPU.
    pub fn reap(&mut self, handle: Handle) -> Result<i32, RuntimeError> {
        if self.pending.is_some() {
            return Err(RuntimeError::SwitchPending);
        }
        self.policy.reap_ready(handle)?;
        Ok(self.policy.reap(handle)?)
    }

    pub fn thread(&self, handle: Handle) -> Result<&Thread, RuntimeError> {
        Ok(self.policy.thread(handle)?)
    }

    pub fn live_threads(&self) -> usize {
        self.policy.live_threads()
    }

    pub fn check_invariants(&self) -> Result<(), &'static str> {
        self.policy.check_invariants()
    }

    pub fn switch_pending(&self) -> bool {
        self.pending.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thread::State;

    fn priority(level: u8) -> Priority {
        Priority::new(level).unwrap()
    }

    fn ready_runtime() -> (SchedulerRuntime<8>, Handle, Handle) {
        let mut runtime = SchedulerRuntime::new();
        runtime.init_idle(0, 0).unwrap();
        let first = runtime.spawn(priority(3), 1, 10).unwrap();
        let second = runtime.spawn(priority(6), 2, 20).unwrap();
        (runtime, first, second)
    }

    #[test]
    fn dispatch_is_two_phase_and_rejects_overlapping_switches() {
        let (mut runtime, _first, second) = ready_runtime();
        let plan = runtime.plan_switch().unwrap();
        assert!(plan.switched);
        assert_eq!(plan.next, second);
        assert!(runtime.switch_pending());
        assert_eq!(runtime.plan_switch(), Err(RuntimeError::SwitchPending));
        runtime.complete_current_switch().unwrap();
        assert!(!runtime.switch_pending());
        runtime.check_invariants().unwrap();
    }

    #[test]
    fn outgoing_thread_remains_on_cpu_until_completion() {
        let (mut runtime, first, second) = ready_runtime();
        runtime.plan_switch().unwrap();
        runtime.complete_current_switch().unwrap();
        assert_eq!(runtime.thread(second).unwrap().state(), State::Running);

        runtime.set_priority(first, priority(7)).unwrap();
        let next = runtime.plan_switch().unwrap();
        assert_eq!(next.prev, Some(second));
        assert_eq!(next.next, first);
        assert!(runtime.switch_pending());
        assert_eq!(runtime.reap(second), Err(RuntimeError::SwitchPending));
        assert!(runtime.thread(second).unwrap().on_cpu());
        runtime.complete_current_switch().unwrap();
        assert!(!runtime.thread(second).unwrap().on_cpu());
        runtime.check_invariants().unwrap();
    }

    #[test]
    fn stale_and_duplicate_completion_are_rejected() {
        let (mut runtime, _, _) = ready_runtime();
        let plan = runtime.plan_switch().unwrap();
        let forged = DispatchPlan {
            sequence: plan.sequence().wrapping_add(1),
            ..plan
        };
        assert_eq!(
            runtime.complete_switch(forged),
            Err(RuntimeError::StaleCompletion)
        );
        runtime.complete_switch(plan).unwrap();
        assert_eq!(
            runtime.complete_switch(plan),
            Err(RuntimeError::StaleCompletion)
        );
    }

    #[test]
    fn same_thread_selection_does_not_create_pending_switch() {
        let mut runtime = SchedulerRuntime::<4>::new();
        runtime.init_idle(0, 0).unwrap();
        let plan = runtime.plan_switch().unwrap();
        assert!(plan.switched);
        runtime.complete_switch(plan).unwrap();

        let same = runtime.plan_switch().unwrap();
        assert!(!same.switched);
        assert_eq!(same.prev, Some(same.next));
        assert!(!runtime.switch_pending());
        assert_eq!(
            runtime.complete_current_switch(),
            Err(RuntimeError::StaleCompletion)
        );
        assert!(!runtime.switch_pending());
        runtime.check_invariants().unwrap();
    }

    #[test]
    fn terminated_stack_is_reapable_only_after_switch_completion() {
        let (mut runtime, first, second) = ready_runtime();
        let initial = runtime.plan_switch().unwrap();
        runtime.complete_switch(initial).unwrap();
        runtime.set_priority(first, priority(7)).unwrap();
        runtime.terminate_current(42).unwrap();
        let away = runtime.plan_switch().unwrap();
        assert_eq!(away.prev, Some(second));
        assert_eq!(away.next, first);
        runtime.complete_current_switch().unwrap();
        assert_eq!(runtime.reap(second), Ok(42));
    }
}

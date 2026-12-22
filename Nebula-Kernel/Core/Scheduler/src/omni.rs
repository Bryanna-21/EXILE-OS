//! Syscall-facing lifecycle adapter for Nebula's canonical dispatcher.
//!
//! This is the supported boundary for migrating OMNI syscall operations away from
//! OMNI Batch 7's private `Sched`. It deliberately uses Nebula `Handle` values:
//! callers must keep an explicit mapping from any legacy OMNI thread ID until the
//! syscall ABI migration is complete.
//!
//! Yield, block, sleep and exit execute the real dispatcher context-switch path.
//! They are unsafe because the dispatcher requires a pinned, installed kernel slot,
//! valid CPU hooks, and the documented interrupt/preemption contract. Wake and
//! metadata queries are bookkeeping operations and do not switch contexts.
//!
//! Address-space values returned here are ownership metadata only. They do not
//! activate CR3 or authorize user-memory access.

use crate::dispatch::{self, KernelSlot};
use crate::kthread::{Error, StackMemory, ThreadParams};
use crate::sched::{BlockOutcome, SleepOutcome, WakeOutcome};
use crate::thread::{AddressSpaceId, BlockReason, Handle, ThreadId, WakeReason};

/// Failure while creating a canonical thread and binding its legacy OMNI identity.
#[derive(Debug)]
pub enum CreateLegacyError {
    Scheduler(Error),
    Identity(IdentityMapError),
}

/// Borrowed view of the one canonical Nebula scheduler/dispatcher instance.
///
/// The slot must remain pinned and installed for the lifetime of all threads it owns.
pub struct SyscallRuntime<'a, const N: usize, M: StackMemory> {
    slot: &'a KernelSlot<N, M>,
}

impl<'a, const N: usize, M: StackMemory> SyscallRuntime<'a, N, M> {
    /// Construct a view over an already installed canonical dispatcher.
    ///
    /// # Safety
    /// The caller guarantees the slot is pinned, installed, and remains alive while
    /// any thread or syscall can use this adapter.
    pub const unsafe fn new(slot: &'a KernelSlot<N, M>) -> Self {
        Self { slot }
    }

    /// Create a canonical thread and bind its legacy OMNI ID before it can be scheduled.
    /// The caller must hold exclusive access to the identity map until this returns.
    pub fn create_legacy(
        &self,
        identities: &mut LegacyThreadMap<N>,
        legacy_id: u32,
        params: ThreadParams,
        address_space: AddressSpaceId,
    ) -> Result<Handle, CreateLegacyError> {
        identities
            .ensure_id_available(legacy_id)
            .map_err(CreateLegacyError::Identity)?;
        // Keep the scheduler locked until the legacy identity is published. Otherwise
        // another CPU could select the new Ready thread in the gap and enter its syscall
        // path before its legacy ID exists.
        self.slot.with(|kernel| {
            let handle = kernel
                .create_in_space(params, address_space)
                .map_err(CreateLegacyError::Scheduler)?;
            // The exclusive map borrow, preflight check and fresh canonical handle make
            // this bind infallible under the scheduler lock.
            identities
                .bind(legacy_id, handle)
                .map_err(CreateLegacyError::Identity)?;
            Ok(handle)
        })
    }

    /// Current canonical scheduler tick count.
    pub fn now(&self) -> u64 {
        self.slot.with(|kernel| kernel.sched().now())
    }

    /// Current canonical handle and globally unique scheduler thread ID.
    pub fn current(&self) -> Option<(Handle, ThreadId)> {
        self.slot.with(|kernel| {
            let handle = kernel.sched().current()?;
            let id = kernel.sched().thread(handle).ok()?.id();
            Some((handle, id))
        })
    }

    /// Address-space ownership metadata for a live thread.
    pub fn address_space_of(&self, handle: Handle) -> Result<AddressSpaceId, Error> {
        self.slot.with(|kernel| kernel.address_space_of(handle))
    }

    /// Resolve and wake a legacy OMNI thread through Nebula's canonical scheduler.
    /// `Ok(None)` means the ID is unmapped or its canonical handle is stale.
    pub fn wake_legacy(
        &self,
        identities: &LegacyThreadMap<N>,
        legacy_id: u32,
    ) -> Result<Option<WakeOutcome>, Error> {
        let Some(handle) = identities.resolve(legacy_id) else {
            return Ok(None);
        };
        self.slot
            .with(|kernel| {
                if kernel.sched().thread(handle).is_err() {
                    return None;
                }
                Some(())
            })
            .ok_or(Error::Thread(crate::thread::Error::Stale))?;
        self.wake(handle).map(Some)
    }

    /// Cancel a mapped legacy OMNI thread through Nebula's canonical scheduler.
    /// Unlike an ordinary event wake, cancellation is recorded explicitly for both
    /// blocked and sleeping threads. `Ok(None)` means the identity is unmapped or stale.
    pub fn cancel_legacy(
        &self,
        identities: &LegacyThreadMap<N>,
        legacy_id: u32,
    ) -> Result<Option<WakeOutcome>, Error> {
        let Some(handle) = identities.resolve(legacy_id) else {
            return Ok(None);
        };
        self.slot
            .with(|kernel| {
                if kernel.sched().thread(handle).is_err() {
                    return None;
                }
                Some(())
            })
            .ok_or(Error::Thread(crate::thread::Error::Stale))?;
        dispatch::cancel(self.slot, handle).map(Some)
    }

    /// Read the canonical address-space ownership metadata for a legacy thread ID.
    /// This does not activate CR3 or authorize user-memory access.
    pub fn address_space_of_legacy(
        &self,
        identities: &LegacyThreadMap<N>,
        legacy_id: u32,
    ) -> Result<Option<AddressSpaceId>, Error> {
        let Some(handle) = identities.resolve(legacy_id) else {
            return Ok(None);
        };
        match self.slot.with(|kernel| kernel.address_space_of(handle)) {
            Ok(space) => Ok(Some(space)),
            Err(Error::Thread(crate::thread::Error::Stale)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Return the legacy ABI identity of the currently running canonical thread.
    /// An absent result means this thread has not been registered for the OMNI ABI.
    pub fn current_legacy_id(&self, identities: &LegacyThreadMap<N>) -> Option<u32> {
        let (handle, _) = self.current()?;
        identities.legacy_id_for(handle)
    }

    /// Read lifecycle state and exit status for a mapped legacy OMNI identity.
    /// A stale or unmapped identity returns `Ok(None)`; the canonical scheduler
    /// remains the sole authority for thread state and termination status.
    pub fn lifecycle_legacy(
        &self,
        identities: &LegacyThreadMap<N>,
        legacy_id: u32,
    ) -> Result<Option<(crate::thread::State, Option<i32>)>, Error> {
        let Some(handle) = identities.resolve(legacy_id) else {
            return Ok(None);
        };
        Ok(self.slot.with(|kernel| {
            kernel
                .sched()
                .thread(handle)
                .ok()
                .map(|thread| (thread.state(), thread.exit_status()))
        }))
    }

    /// Terminate the currently running thread only when its canonical handle is
    /// explicitly bound to the supplied legacy OMNI identity.
    ///
    /// A mismatched identity is rejected without terminating any thread. On a
    /// matching identity this transfers control through Nebula's real exit path
    /// and never returns to the terminated thread.
    ///
    /// # Safety
    /// Caller must satisfy the canonical dispatcher's context-switch contract.
    pub unsafe fn exit_legacy(
        &self,
        identities: &LegacyThreadMap<N>,
        legacy_id: u32,
        status: i32,
    ) -> Result<(), Error> {
        let Some((current, _)) = self.current() else {
            return Err(Error::Thread(crate::thread::Error::NoCurrent));
        };
        if identities.resolve(legacy_id) != Some(current) {
            return Err(Error::Thread(crate::thread::Error::NotCurrent));
        }
        // SAFETY: identity was checked against the canonical current handle.
        unsafe { self.exit_current(status) }
    }

    /// Execute the OMNI yield operation only when the caller is explicitly mapped.
    ///
    /// # Safety
    /// Caller must satisfy the canonical dispatcher's context-switch contract.
    pub unsafe fn yield_legacy(
        &self,
        identities: &LegacyThreadMap<N>,
        legacy_id: u32,
    ) -> Result<Option<()>, Error> {
        let Some((current, _)) = self.current() else {
            return Ok(None);
        };
        if identities.resolve(legacy_id) != Some(current) {
            return Ok(None);
        }
        // SAFETY: forwarded to the caller's dispatcher contract.
        unsafe { self.yield_now()? };
        Ok(Some(()))
    }

    /// Execute OMNI's tick-based sleep for the mapped current thread.
    ///
    /// # Safety
    /// Caller must satisfy the canonical dispatcher's context-switch contract.
    pub unsafe fn sleep_legacy(
        &self,
        identities: &LegacyThreadMap<N>,
        legacy_id: u32,
        ticks: u64,
    ) -> Result<Option<SleepOutcome>, Error> {
        let Some((current, _)) = self.current() else {
            return Ok(None);
        };
        if identities.resolve(legacy_id) != Some(current) {
            return Ok(None);
        }
        // SAFETY: forwarded to the caller's dispatcher contract.
        unsafe { self.sleep_current(ticks) }.map(Some)
    }

    /// Sleep through Nebula's canonical dispatcher and translate the resumed thread's
    /// recorded wake reason into the legacy OMNI result model.
    ///
    /// A missing or changed current-thread identity is rejected; the adapter never
    /// guesses which thread resumed or converts an unknown wake reason into a timeout.
    ///
    /// # Safety
    /// Caller must satisfy the canonical dispatcher's context-switch contract.
    pub unsafe fn sleep_legacy_translated(
        &self,
        identities: &LegacyThreadMap<N>,
        legacy_id: u32,
        ticks: u64,
    ) -> Result<Option<crate::omni_sleep::OmniSleepResult>, Error> {
        let identities_ptr = identities as *const LegacyThreadMap<N>;
        // SAFETY: the shared reference is used only to obtain its stable pointer; the
        // pointer-based implementation reacquires short references on each side of the switch.
        unsafe { self.sleep_legacy_translated_ptr(identities_ptr, legacy_id, ticks) }
    }

    /// Pointer-based variant that does not retain a LegacyThreadMap reference across a switch.
    ///
    /// # Safety
    /// The pointer must remain valid and identity-map mutation must be serialized with this call.
    pub unsafe fn sleep_legacy_translated_ptr(
        &self,
        identities: *const LegacyThreadMap<N>,
        legacy_id: u32,
        ticks: u64,
    ) -> Result<Option<crate::omni_sleep::OmniSleepResult>, Error> {
        if identities.is_null() {
            return Ok(None);
        }
        let Some((current, _)) = self.current() else {
            return Ok(None);
        };
        // SAFETY: caller guarantees a valid static map; this short borrow ends before switching.
        let caller_matches = unsafe { (&*identities).resolve(legacy_id) == Some(current) };
        if !caller_matches {
            return Ok(None);
        }
        // SAFETY: forwarded to the caller's dispatcher contract; no map reference is live.
        let outcome = unsafe { self.sleep_current(ticks) }?;
        let Some((resumed, _)) = self.current() else {
            return Err(Error::Thread(crate::thread::Error::NoCurrent));
        };
        // SAFETY: reacquire the identity map only after the context switch.
        let resumed_matches = unsafe { (&*identities).resolve(legacy_id) == Some(resumed) };
        if !resumed_matches {
            return Err(Error::Thread(crate::thread::Error::NotCurrent));
        }
        let wake_reason = if outcome == SleepOutcome::Immediate {
            crate::thread::WakeReason::None
        } else {
            self.slot.with(|kernel| {
                kernel
                    .sched()
                    .thread(resumed)
                    .map(|thread| thread.wake_reason())
            })?
        };
        Ok(Some(crate::omni_sleep::translate_sleep_result(
            outcome,
            wake_reason,
        )))
    }

    /// Block the mapped current OMNI thread through the canonical dispatcher.
    /// The canonical scheduler retains its pending-wakeup protocol; a wake racing
    /// with this call is consumed without losing the thread.
    ///
    /// # Safety
    /// Caller must satisfy the canonical dispatcher's context-switch contract.
    pub unsafe fn block_legacy(
        &self,
        identities: &LegacyThreadMap<N>,
        legacy_id: u32,
        reason: BlockReason,
    ) -> Result<Option<BlockOutcome>, Error> {
        let Some((current, _)) = self.current() else {
            return Ok(None);
        };
        if identities.resolve(legacy_id) != Some(current) {
            return Ok(None);
        }
        // SAFETY: the caller provides the dispatcher's pinned-slot/interrupt contract.
        unsafe { self.block_current(reason) }.map(Some)
    }

    /// Wait for a mapped OMNI target to terminate using Nebula's canonical join queue.
    /// Both caller and target identities are checked before the context switch.
    ///
    /// # Safety
    /// Caller must satisfy the canonical dispatcher's context-switch contract.
    pub unsafe fn join_legacy(
        &self,
        identities: &LegacyThreadMap<N>,
        caller_legacy_id: u32,
        target_legacy_id: u32,
    ) -> Result<Option<BlockOutcome>, Error> {
        let identities_ptr = identities as *const LegacyThreadMap<N>;
        // SAFETY: the map is borrowed only for the pre/post-switch identity checks.
        unsafe { self.join_legacy_ptr(identities_ptr, caller_legacy_id, target_legacy_id) }
    }

    /// Pointer-based join adapter. It deliberately ends every identity-map borrow
    /// before the context switch and reacquires the map only after the caller resumes.
    ///
    /// # Safety
    /// The pointer must remain valid, and identity-map mutation must be serialized with
    /// this call for its full duration. The caller must also satisfy the dispatcher's
    /// pinned-slot, interrupt and preemption contract.
    pub unsafe fn join_legacy_ptr(
        &self,
        identities: *const LegacyThreadMap<N>,
        caller_legacy_id: u32,
        target_legacy_id: u32,
    ) -> Result<Option<BlockOutcome>, Error> {
        if identities.is_null() {
            return Ok(None);
        }
        let Some((current, _)) = self.current() else {
            return Ok(None);
        };
        // SAFETY: caller guarantees a valid map; this short borrow ends before switching.
        let caller_matches = unsafe { (&*identities).resolve(caller_legacy_id) == Some(current) };
        if !caller_matches {
            return Ok(None);
        }
        // SAFETY: the target lookup is also completed before switching; no map reference
        // remains live while the target runs or while another thread may update metadata.
        let target = unsafe { (&*identities).resolve(target_legacy_id) };
        let Some(target) = target else {
            return Ok(None);
        };
        let live = self
            .slot
            .with(|kernel| kernel.sched().thread(target).is_ok());
        if !live {
            return Ok(None);
        }
        // SAFETY: both bindings were validated and the canonical scheduler confirmed
        // the target immediately before the join operation.
        let outcome = unsafe { dispatch::join_wait(self.slot, target) }?;
        let Some((resumed, _)) = self.current() else {
            return Err(Error::Thread(crate::thread::Error::NoCurrent));
        };
        // SAFETY: reacquire the map only after the context switch has completed.
        let resumed_matches = unsafe { (&*identities).resolve(caller_legacy_id) == Some(resumed) };
        if !resumed_matches {
            return Err(Error::Thread(crate::thread::Error::NotCurrent));
        }
        Ok(Some(outcome))
    }

    /// Honour a pending timer/remote-wake reschedule at a safe thread-context point.
    ///
    /// # Safety
    /// Caller must satisfy the canonical dispatcher's interrupt/preemption contract.
    pub unsafe fn preempt_point(&self) -> Result<bool, Error> {
        // SAFETY: forwarded to the caller's dispatcher contract.
        unsafe { dispatch::preempt_point_irqsafe(self.slot) }
    }

    /// Voluntarily yield through Nebula's real context-switch backend.
    ///
    /// # Safety
    /// Caller must satisfy `dispatch::yield_now`'s safety contract.
    pub unsafe fn yield_now(&self) -> Result<(), Error> {
        // SAFETY: forwarded to the caller's dispatcher contract.
        unsafe { dispatch::yield_now(self.slot) }
    }

    /// Block the current thread, preserving Nebula's pending-wakeup semantics.
    ///
    /// # Safety
    /// Caller must satisfy `dispatch::block_current`'s safety contract.
    pub unsafe fn block_current(&self, reason: BlockReason) -> Result<BlockOutcome, Error> {
        // SAFETY: forwarded to the caller's dispatcher contract.
        unsafe { dispatch::block_current(self.slot, reason) }
    }

    /// Block the current thread on an event for at most `ticks` scheduler ticks.
    /// Pending wakeups are consumed before the thread is put to sleep.
    ///
    /// # Safety
    /// Caller must satisfy the canonical dispatcher's context-switch contract.
    pub unsafe fn block_current_until(
        &self,
        reason: BlockReason,
        ticks: u64,
    ) -> Result<BlockOutcome, Error> {
        // SAFETY: forwarded to the caller's dispatcher contract.
        unsafe { dispatch::block_current_until(self.slot, reason, ticks) }
    }
    /// Block on an event, optionally bounded by scheduler ticks, and translate the
    /// resumed thread's canonical wake reason. The identity map is checked both
    /// before and after the context switch; no map borrow crosses the switch.
    ///
    /// # Safety
    /// Caller must satisfy the canonical dispatcher's context-switch contract. The identity-map
    /// pointer must remain valid and serialized with mutation for the duration of this call.
    pub unsafe fn block_legacy_translated(
        &self,
        identities: *const LegacyThreadMap<N>,
        legacy_id: u32,
        reason: BlockReason,
        deadline: Option<u64>,
    ) -> Result<Option<crate::omni_sleep::OmniSleepResult>, Error> {
        if identities.is_null() {
            return Ok(None);
        }
        let Some((current, _)) = self.current() else {
            return Ok(None);
        };
        // SAFETY: caller guarantees a live identity map; this short borrow ends before switching.
        let caller_matches = unsafe { (&*identities).resolve(legacy_id) == Some(current) };
        if !caller_matches {
            return Ok(None);
        }
        let outcome = match deadline {
            Some(deadline) => {
                // SAFETY: forwarded to the dispatcher's pinned-slot contract.
                unsafe { dispatch::block_current_until_deadline(self.slot, reason, deadline) }?
            }
            None => {
                // SAFETY: forwarded to the dispatcher's pinned-slot contract.
                unsafe { dispatch::block_current(self.slot, reason) }?
            }
        };
        let Some((resumed, _)) = self.current() else {
            return Err(Error::Thread(crate::thread::Error::NoCurrent));
        };
        // SAFETY: reacquire the identity map only after the context switch.
        let resumed_matches = unsafe { (&*identities).resolve(legacy_id) == Some(resumed) };
        if !resumed_matches {
            return Err(Error::Thread(crate::thread::Error::NotCurrent));
        }
        let wake_reason = self.slot.with(|kernel| {
            kernel
                .sched()
                .thread(resumed)
                .map(|thread| thread.wake_reason())
        })?;
        let result = if outcome == BlockOutcome::Continue {
            match wake_reason {
                WakeReason::Cancelled => crate::omni_sleep::OmniSleepResult::Cancelled,
                WakeReason::Timeout => crate::omni_sleep::OmniSleepResult::Timeout,
                _ => crate::omni_sleep::OmniSleepResult::Woken,
            }
        } else {
            crate::omni_sleep::translate_sleep_result(
                crate::sched::SleepOutcome::Sleeping,
                wake_reason,
            )
        };
        Ok(Some(result))
    }
    /// Sleep for scheduler ticks; zero ticks follows Nebula's yield behavior.
    ///
    /// # Safety
    /// Caller must satisfy `dispatch::sleep_current`'s safety contract.
    pub unsafe fn sleep_current(&self, ticks: u64) -> Result<SleepOutcome, Error> {
        // SAFETY: forwarded to the caller's dispatcher contract.
        unsafe { dispatch::sleep_current(self.slot, ticks) }
    }

    /// Sleep and translate the canonical wake reason without retaining a legacy
    /// identity-map borrow across the context switch.
    ///
    /// # Safety
    /// Caller must satisfy `dispatch::sleep_current`'s safety contract.
    pub unsafe fn sleep_current_translated(
        &self,
        ticks: u64,
    ) -> Result<crate::omni_sleep::OmniSleepResult, Error> {
        // SAFETY: forwarded to the caller's dispatcher contract.
        let outcome = unsafe { self.sleep_current(ticks) }?;
        let Some((resumed, _)) = self.current() else {
            return Err(Error::Thread(crate::thread::Error::NoCurrent));
        };
        let wake_reason = if outcome == SleepOutcome::Immediate {
            WakeReason::None
        } else {
            self.slot.with(|kernel| {
                kernel
                    .sched()
                    .thread(resumed)
                    .map(|thread| thread.wake_reason())
            })?
        };
        Ok(crate::omni_sleep::translate_sleep_result(
            outcome,
            wake_reason,
        ))
    }

    /// Wake a blocked or sleeping thread. Does not switch the calling context.
    pub fn wake(&self, handle: Handle) -> Result<WakeOutcome, Error> {
        dispatch::wake(self.slot, handle)
    }

    /// Timer tick accounting; never performs a context switch itself.
    pub fn tick(&self) -> bool {
        dispatch::tick(self.slot)
    }

    /// Terminate the current thread and never return to it.
    ///
    /// # Safety
    /// Caller must satisfy `dispatch::exit_current`'s safety contract.
    pub unsafe fn exit_current(&self, status: i32) -> ! {
        // SAFETY: forwarded to the caller's dispatcher contract.
        unsafe { dispatch::exit_current(self.slot, status) }
    }

    /// Terminate the mapped current OMNI thread and publish process exit metadata only
    /// after the canonical scheduler has accepted the termination transition.
    ///
    /// # Safety
    /// The identity pointer must remain valid and mutation serialized for this call.
    /// Caller must satisfy the dispatcher's pinned-slot and interrupt contract.
    pub unsafe fn exit_legacy_with_ptr(
        &self,
        identities: *const LegacyThreadMap<N>,
        legacy_id: u32,
        status: i32,
        after_terminate: impl FnOnce(u32, i32),
    ) -> Result<(), Error> {
        if identities.is_null() {
            return Err(Error::Thread(crate::thread::Error::NotCurrent));
        }
        let Some((current, _)) = self.current() else {
            return Err(Error::Thread(crate::thread::Error::NoCurrent));
        };
        // SAFETY: caller guarantees a live map; the borrow ends before the scheduler switch.
        let caller_matches = unsafe { (&*identities).resolve(legacy_id) == Some(current) };
        if !caller_matches {
            return Err(Error::Thread(crate::thread::Error::NotCurrent));
        }
        // SAFETY: current identity was validated and the caller supplies the dispatcher contract.
        unsafe {
            dispatch::exit_current_with(self.slot, status, |_| {
                after_terminate(legacy_id, status);
            })
        }
    }

    /// Reap terminated legacy threads only after the canonical dispatcher confirms
    /// that their context switch has completed. Successful reaping also removes the
    /// legacy-ID binding, preventing a stale ABI identity from surviving slot reuse.
    /// Reap exactly one terminated legacy identity after its caller has completed any
    /// process-level wait transaction. The identity is removed only after scheduler destroy
    /// succeeds, so a failed destroy never leaves an untracked live stack.
    pub fn reap_terminated_legacy_id(
        &self,
        identities: &mut LegacyThreadMap<N>,
        legacy_id: u32,
    ) -> Option<i32> {
        let handle = identities.resolve(legacy_id)?;
        let status = self.slot.with(|kernel| {
            let thread = kernel.sched().thread(handle).ok()?;
            if thread.state() != crate::thread::State::Terminated {
                return None;
            }
            kernel.destroy(handle).ok()
        })?;
        identities.unbind(legacy_id)?;
        Some(status)
    }

    pub fn reap_terminated_legacy(
        &self,
        identities: &mut LegacyThreadMap<N>,
        mut report: impl FnMut(u32, i32),
    ) -> usize {
        let mut candidates = [None; N];
        for (index, candidate) in candidates.iter_mut().enumerate() {
            *candidate = identities.legacy_id_at(index);
        }
        let mut reaped = 0;
        for legacy_id in candidates.into_iter().flatten() {
            let Some(handle) = identities.resolve(legacy_id) else {
                continue;
            };
            let status = self.slot.with(|kernel| {
                let thread = kernel.sched().thread(handle).ok()?;
                if thread.state() != crate::thread::State::Terminated {
                    return None;
                }
                // The dispatcher destroy path enforces off-CPU/reap-ready before
                // scrubbing and releasing the owned kernel stack.
                kernel.destroy(handle).ok()
            });
            if let Some(status) = status {
                identities.unbind(legacy_id);
                report(legacy_id, status);
                reaped += 1;
            }
        }
        reaped
    }
}

/// A legacy OMNI thread ID paired with its canonical Nebula handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LegacyThreadBinding {
    legacy_id: u32,
    handle: Handle,
}

/// Errors reported while maintaining the temporary OMNI-to-Nebula identity map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityMapError {
    Full,
    DuplicateLegacyId,
    DuplicateHandle,
}

/// Fixed-capacity bridge for the old OMNI syscall ABI's generation-checked u32 IDs.
///
/// The map owns no threads and never manufactures handles. A binding is valid only
/// while the corresponding Nebula handle remains live; runtime lookups verify that
/// condition against the canonical scheduler before performing an operation.
pub struct LegacyThreadMap<const N: usize> {
    entries: [Option<LegacyThreadBinding>; N],
}

impl<const N: usize> Default for LegacyThreadMap<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> LegacyThreadMap<N> {
    pub const fn new() -> Self {
        Self { entries: [None; N] }
    }

    /// Check the ID/capacity portion of a binding before allocating a canonical thread.
    pub fn ensure_id_available(&self, legacy_id: u32) -> Result<(), IdentityMapError> {
        if self
            .entries
            .iter()
            .flatten()
            .any(|entry| entry.legacy_id == legacy_id)
        {
            return Err(IdentityMapError::DuplicateLegacyId);
        }
        if self.entries.iter().all(Option::is_some) {
            return Err(IdentityMapError::Full);
        }
        Ok(())
    }

    /// Associate one legacy ABI identity with a real, caller-supplied Nebula handle.
    pub fn bind(&mut self, legacy_id: u32, handle: Handle) -> Result<(), IdentityMapError> {
        if self
            .entries
            .iter()
            .flatten()
            .any(|entry| entry.legacy_id == legacy_id)
        {
            return Err(IdentityMapError::DuplicateLegacyId);
        }
        if self
            .entries
            .iter()
            .flatten()
            .any(|entry| entry.handle == handle)
        {
            return Err(IdentityMapError::DuplicateHandle);
        }
        let slot = self
            .entries
            .iter_mut()
            .find(|entry| entry.is_none())
            .ok_or(IdentityMapError::Full)?;
        *slot = Some(LegacyThreadBinding { legacy_id, handle });
        Ok(())
    }

    /// Resolve a legacy ID without assuming that the underlying thread is still live.
    pub fn resolve(&self, legacy_id: u32) -> Option<Handle> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.legacy_id == legacy_id)
            .map(|entry| entry.handle)
    }

    /// Return the legacy ID stored in a map slot, if occupied.
    fn legacy_id_at(&self, index: usize) -> Option<u32> {
        self.entries
            .get(index)
            .copied()
            .flatten()
            .map(|entry| entry.legacy_id)
    }

    /// Find the legacy ABI identity associated with a canonical handle.
    pub fn legacy_id_for(&self, handle: Handle) -> Option<u32> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.handle == handle)
            .map(|entry| entry.legacy_id)
    }

    /// Remove one binding after the corresponding canonical thread has been reaped.
    pub fn unbind(&mut self, legacy_id: u32) -> Option<Handle> {
        let slot = self
            .entries
            .iter_mut()
            .find(|entry| entry.is_some_and(|binding| binding.legacy_id == legacy_id))?;
        slot.take().map(|binding| binding.handle)
    }

    pub fn len(&self) -> usize {
        self.entries.iter().filter(|entry| entry.is_some()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod identity_map_tests {
    use super::*;
    use crate::sched::Scheduler;
    use crate::thread::Priority;

    fn handles() -> (Handle, Handle) {
        let mut scheduler = Scheduler::<2>::new();
        let first = scheduler.spawn(Priority::DEFAULT, 0x1000, 0).unwrap();
        let second = scheduler.spawn(Priority::DEFAULT, 0x2000, 0).unwrap();
        (first, second)
    }

    #[test]
    fn legacy_ids_resolve_only_to_explicit_canonical_handles() {
        let (first, second) = handles();
        let mut map = LegacyThreadMap::<2>::new();
        assert_eq!(map.resolve(0x0001_0000), None);
        map.bind(0x0001_0000, first).unwrap();
        map.bind(0x0002_0000, second).unwrap();
        assert_eq!(map.resolve(0x0001_0000), Some(first));
        assert_eq!(map.resolve(0x0002_0000), Some(second));
        assert_eq!(map.len(), 2);
    }

    #[test]
    fn legacy_identity_lookup_is_bidirectional() {
        let (first, second) = handles();
        let mut map = LegacyThreadMap::<2>::new();
        map.bind(0x0001_0000, first).unwrap();
        map.bind(0x0002_0000, second).unwrap();
        assert_eq!(map.legacy_id_for(first), Some(0x0001_0000));
        assert_eq!(map.legacy_id_for(second), Some(0x0002_0000));
    }

    #[test]
    fn duplicate_ids_and_handles_are_rejected() {
        let (first, second) = handles();
        let mut map = LegacyThreadMap::<2>::new();
        map.bind(7, first).unwrap();
        assert_eq!(
            map.bind(7, second),
            Err(IdentityMapError::DuplicateLegacyId)
        );
        assert_eq!(map.bind(8, first), Err(IdentityMapError::DuplicateHandle));
        assert_eq!(map.len(), 1);
    }

    #[test]
    fn unbind_allows_generation_distinct_legacy_identity_to_reuse_slot() {
        let (first, second) = handles();
        let mut map = LegacyThreadMap::<1>::new();
        map.bind(0x0001_0000, first).unwrap();
        assert_eq!(map.unbind(0x0001_0000), Some(first));
        assert_eq!(map.resolve(0x0001_0000), None);
        map.bind(0x0002_0000, second).unwrap();
        assert_eq!(map.resolve(0x0002_0000), Some(second));
    }

    #[test]
    fn capacity_exhaustion_does_not_overwrite_existing_binding() {
        let (first, second) = handles();
        let mut map = LegacyThreadMap::<1>::new();
        map.bind(1, first).unwrap();
        assert_eq!(map.bind(2, second), Err(IdentityMapError::Full));
        assert_eq!(map.resolve(1), Some(first));
        assert_eq!(map.resolve(2), None);
    }
}

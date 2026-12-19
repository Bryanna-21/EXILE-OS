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
use crate::kthread::{Error, StackMemory};
use crate::sched::{BlockOutcome, SleepOutcome, WakeOutcome};
use crate::thread::{AddressSpaceId, BlockReason, Handle, ThreadId};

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

    /// Sleep for scheduler ticks; zero ticks follows Nebula's yield behavior.
    ///
    /// # Safety
    /// Caller must satisfy `dispatch::sleep_current`'s safety contract.
    pub unsafe fn sleep_current(&self, ticks: u64) -> Result<SleepOutcome, Error> {
        // SAFETY: forwarded to the caller's dispatcher contract.
        unsafe { dispatch::sleep_current(self.slot, ticks) }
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
}

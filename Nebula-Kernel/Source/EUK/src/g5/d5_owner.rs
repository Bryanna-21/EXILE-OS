//! Concrete G5 ownership adapter over the real D5 process table and scheduler.
//!
//! This adapter borrows both kernel-owned structures. It does not create a second
//! process registry, cache identities, or claim ownership from syscall arguments.
use crate::{
    g5::{errors::Errno, owner_context::ThreadOwnerResolver, process_identity::ProcessIdentity},
    process::ProcessTable,
    sched::Scheduler,
    thread::Handle,
};

pub struct D5OwnerResolver<'a, const P: usize, const N: usize> {
    scheduler: &'a Scheduler<N>,
    processes: &'a ProcessTable<P>,
}

impl<'a, const P: usize, const N: usize> D5OwnerResolver<'a, P, N> {
    pub const fn new(scheduler: &'a Scheduler<N>, processes: &'a ProcessTable<P>) -> Self {
        Self {
            scheduler,
            processes,
        }
    }
}

impl<const P: usize, const N: usize> ThreadOwnerResolver for D5OwnerResolver<'_, P, N> {
    type Thread = Handle;

    fn current_thread(&self) -> Option<Self::Thread> {
        self.scheduler.current()
    }

    fn is_idle(&self, thread: Self::Thread) -> bool {
        self.scheduler
            .thread(thread)
            .map_or(true, |record| record.is_idle())
    }

    fn process_of(&self, thread: Self::Thread) -> Option<ProcessIdentity> {
        let (pid, generation) = self.processes.live_owner_identity(thread)?;
        ProcessIdentity::from_kernel(pid, generation)
    }
}

/// Resolve the current thread into a trusted, generation-bound caller identity.
pub fn current_d5_caller<const P: usize, const N: usize>(
    scheduler: &Scheduler<N>,
    processes: &ProcessTable<P>,
) -> Result<crate::g5::owner_context::TrustedCaller<Handle>, Errno> {
    let resolver = D5OwnerResolver::new(scheduler, processes);
    crate::g5::owner_context::current_caller(&resolver).map_err(|error| match error {
        crate::g5::owner_context::OwnerError::NoCurrentThread
        | crate::g5::owner_context::OwnerError::IdleThread => Errno::Permission,
        crate::g5::owner_context::OwnerError::NoLiveProcess => Errno::NoEntry,
    })
}

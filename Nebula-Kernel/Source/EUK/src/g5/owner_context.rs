//! Kernel-only thread-to-process binding.
//!
//! A caller identity is derived from the current scheduler thread and the live D5
//! process table. It is never accepted from syscall registers or user memory.
use crate::g5::process_identity::ProcessIdentity;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnerError {
    NoCurrentThread,
    NoLiveProcess,
    IdleThread,
}

pub(crate) trait ThreadOwnerResolver {
    type Thread: Copy;

    fn current_thread(&self) -> Option<Self::Thread>;
    fn is_idle(&self, thread: Self::Thread) -> bool;
    fn process_of(&self, thread: Self::Thread) -> Option<ProcessIdentity>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrustedCaller<T: Copy> {
    thread: T,
    identity: ProcessIdentity,
}

impl<T: Copy> TrustedCaller<T> {
    pub const fn thread(self) -> T {
        self.thread
    }

    pub const fn identity(self) -> ProcessIdentity {
        self.identity
    }
}

/// Resolve the current thread into a trusted, generation-bound caller identity.
///
/// Kept crate-private so external callers cannot provide a fabricated resolver.
pub(crate) fn current_caller<R: ThreadOwnerResolver>(
    resolver: &R,
) -> Result<TrustedCaller<R::Thread>, OwnerError> {
    let thread = resolver
        .current_thread()
        .ok_or(OwnerError::NoCurrentThread)?;

    if resolver.is_idle(thread) {
        return Err(OwnerError::IdleThread);
    }

    let identity = resolver
        .process_of(thread)
        .ok_or(OwnerError::NoLiveProcess)?;

    Ok(TrustedCaller { thread, identity })
}

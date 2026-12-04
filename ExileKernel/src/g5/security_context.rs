//! Immutable identity + mutable policy bundle passed to the G5 dispatcher.
use crate::g5::{
    owner_context::TrustedCaller,
    policy::SyscallPolicy,
    process_identity::ProcessIdentity,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecurityContext {
    identity: ProcessIdentity,
    policy: SyscallPolicy,
}

impl SecurityContext {
    /// Build a context only from a caller resolved by the kernel's D5 ownership adapter.
    ///
    /// This is crate-private: syscall entry code must not accept a raw process identity
    /// supplied by an untrusted caller.
    pub(crate) const fn from_trusted_caller<T: Copy>(
        caller: TrustedCaller<T>,
        policy: SyscallPolicy,
    ) -> Self {
        Self {
            identity: caller.identity(),
            policy,
        }
    }

    pub const fn identity(&self) -> ProcessIdentity {
        self.identity
    }

    pub const fn policy(&self) -> &SyscallPolicy {
        &self.policy
    }

    pub fn policy_mut_before_seal(
        &mut self,
    ) -> Result<&mut SyscallPolicy, crate::g5::errors::Errno> {
        if self.policy.is_sealed() {
            Err(crate::g5::errors::Errno::Permission)
        } else {
            Ok(&mut self.policy)
        }
    }

    pub fn seal(&mut self) {
        self.policy.seal();
    }
}

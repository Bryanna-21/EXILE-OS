//! Fixed-capacity per-process syscall policy registry, keyed by D5-derived identity.
//!
//! Policy records are intentionally retained: this module has no trusted combined
//! D5+B3 teardown completion proof. Do not add removal based on a caller-supplied
//! Boolean or on D5 state alone. Until unified lifecycle integration exists, records
//! consume capacity rather than risk reusing policy state for a live process.
use crate::g5::{
    errors::Errno,
    policy::SyscallPolicy,
    process_identity::ProcessIdentity,
};

#[derive(Clone, Copy)]
struct Record {
    identity: ProcessIdentity,
    policy: SyscallPolicy,
}

pub struct ProcessPolicyTable<const N: usize> {
    records: [Option<Record>; N],
}

impl<const N: usize> ProcessPolicyTable<N> {
    pub const fn new() -> Self {
        Self { records: [None; N] }
    }

    /// Insert a process with no syscall permissions.
    ///
    /// Permissions must be granted explicitly before the policy is sealed.
    pub fn insert(&mut self, identity: ProcessIdentity) -> Result<(), Errno> {
        if self.records.iter().flatten().any(|record| record.identity == identity) {
            return Err(Errno::Busy);
        }

        let slot = self.records.iter_mut().find(|record| record.is_none())
            .ok_or(Errno::NoMemory)?;

        *slot = Some(Record {
            identity,
            policy: SyscallPolicy::deny_all(),
        });
        Ok(())
    }

    pub fn policy(&self, identity: ProcessIdentity) -> Result<&SyscallPolicy, Errno> {
        self.records.iter().flatten()
            .find(|record| record.identity == identity)
            .map(|record| &record.policy)
            .ok_or(Errno::NoEntry)
    }

    pub fn allow_before_seal(
        &mut self,
        identity: ProcessIdentity,
        number: u16,
    ) -> Result<(), Errno> {
        let record = self.records.iter_mut().flatten()
            .find(|record| record.identity == identity)
            .ok_or(Errno::NoEntry)?;
        record.policy.allow(number)
    }

    pub fn deny_before_seal(
        &mut self,
        identity: ProcessIdentity,
        number: u16,
    ) -> Result<(), Errno> {
        let record = self.records.iter_mut().flatten()
            .find(|record| record.identity == identity)
            .ok_or(Errno::NoEntry)?;
        record.policy.deny(number)
    }

    pub fn seal(&mut self, identity: ProcessIdentity) -> Result<(), Errno> {
        let record = self.records.iter_mut().flatten()
            .find(|record| record.identity == identity)
            .ok_or(Errno::NoEntry)?;
        record.policy.seal();
        Ok(())
    }


}

impl<const N: usize> Default for ProcessPolicyTable<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(pid: u64, generation: u32) -> ProcessIdentity {
        ProcessIdentity::from_kernel(pid, generation).unwrap()
    }

    #[test]
    fn new_process_policy_is_always_default_deny() {
        let id = identity(42, 1);
        let mut table = ProcessPolicyTable::<2>::new();

        table.insert(id).unwrap();

        let policy = table.policy(id).unwrap();
        assert!(!policy.permits(0));
        assert!(!policy.permits(5));
        assert!(!policy.permits(0x49));
        assert!(!policy.is_sealed());
    }

    #[test]
    fn permissions_are_identity_scoped_and_sealing_is_enforced() {
        let first = identity(42, 1);
        let second = identity(42, 2);
        let mut table = ProcessPolicyTable::<2>::new();

        table.insert(first).unwrap();
        table.insert(second).unwrap();

        table.allow_before_seal(first, 5).unwrap();
        assert!(table.policy(first).unwrap().permits(5));
        assert!(!table.policy(second).unwrap().permits(5));

        table.seal(first).unwrap();
        assert_eq!(table.allow_before_seal(first, 6), Err(Errno::Permission));
        assert_eq!(table.deny_before_seal(first, 5), Err(Errno::Permission));
    }

    #[test]
    fn duplicate_identity_and_capacity_are_rejected() {
        let first = identity(42, 1);
        let second = identity(43, 1);
        let mut table = ProcessPolicyTable::<1>::new();

        table.insert(first).unwrap();
        assert_eq!(table.insert(first), Err(Errno::Busy));
        assert_eq!(table.insert(second), Err(Errno::NoMemory));
    }

}

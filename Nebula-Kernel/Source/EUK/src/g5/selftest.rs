//! Focused hostile-input and lifecycle tests for G5 policy primitives.
#[cfg(test)]mod tests{
 use crate::g5::{abi::RegisterArgs,arguments::SyscallArgs,audit::{AuditRing,EventKind},errors::Errno,numbers,policy::SyscallPolicy,process_identity::ProcessIdentity,user_range::{validate_user_range,USER_END}};
 #[test]fn unknown_and_reserved_syscalls_rejected(){assert!(SyscallArgs::try_from(RegisterArgs::new(u64::MAX,[0;6])).is_err());assert!(numbers::is_reserved(0x20));}
 #[test]fn policy_is_default_deny_and_sealable(){let mut p=SyscallPolicy::deny_all();assert!(!p.permits(1));p.allow(1).unwrap();assert!(p.permits(1));p.seal();assert_eq!(p.allow(2),Err(Errno::Permission));}
 #[test]fn hostile_ranges_rejected(){assert!(validate_user_range(USER_END-1,2).is_err());assert!(validate_user_range(u64::MAX,4).is_err());}
 #[test]fn audit_ring_is_bounded(){let mut a=AuditRing::<2>::new();for _ in 0..3{a.record(7,EventKind::SyscallDenied,1)}assert_eq!(a.len(),2);assert_eq!(a.dropped(),1);}
 #[test]fn identity_rejects_reserved_zero(){assert!(ProcessIdentity::from_kernel(0,1).is_none());assert!(ProcessIdentity::from_kernel(1,0).is_none());}
}

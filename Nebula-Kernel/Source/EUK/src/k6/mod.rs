#![no_std]
//! K6 fail-closed integration acceptance gate.
//!
//! Existing subsystem owners remain authoritative. This module accepts only explicit evidence;
//! it does not create a second allocator, process table, scheduler, IPC registry, device owner,
//! or boot-authentication implementation.

#[cfg(test)]
extern crate std;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct IntegrationEvidence {
    pub k2_memory_runtime: bool,
    pub k2_trap_scheduler_runtime: bool,
    pub k3_process_runtime: bool,
    pub k3_abi_security_runtime: bool,
    pub k4_smp_teardown_runtime: bool,
    pub k4_device_dma_runtime: bool,
    pub k_service_runtime: bool,
    pub k5_boot_authentication: bool,
    pub k5_durable_anti_rollback: bool,
    pub qemu_pc_matrix: bool,
    pub qemu_q35_matrix: bool,
    pub security_review: bool,
    pub physical_hardware_acceptance: bool,
}

impl IntegrationEvidence {
    pub const DENIED: Self = Self {
        k2_memory_runtime: false,
        k2_trap_scheduler_runtime: false,
        k3_process_runtime: false,
        k3_abi_security_runtime: false,
        k4_smp_teardown_runtime: false,
        k4_device_dma_runtime: false,
        k_service_runtime: false,
        k5_boot_authentication: false,
        k5_durable_anti_rollback: false,
        qemu_pc_matrix: false,
        qemu_q35_matrix: false,
        security_review: false,
        physical_hardware_acceptance: false,
    };

    pub const fn authorizes_k6_activation(&self) -> bool {
        self.k2_memory_runtime
            && self.k2_trap_scheduler_runtime
            && self.k3_process_runtime
            && self.k3_abi_security_runtime
            && self.k4_smp_teardown_runtime
            && self.k4_device_dma_runtime
            && self.k_service_runtime
            && self.k5_boot_authentication
            && self.k5_durable_anti_rollback
            && self.qemu_pc_matrix
            && self.qemu_q35_matrix
            && self.security_review
            && self.physical_hardware_acceptance
    }
}

pub const DEFAULT_BOOT_PATH_MAY_CHANGE: bool = false;
pub const DUPLICATE_OWNERSHIP_MODELS_ALLOWED: bool = false;
pub const RELEASE_AUTHORIZED_BY_DEFAULT: bool = false;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_evidence_denies_activation() {
        assert!(!IntegrationEvidence::DENIED.authorizes_k6_activation());
    }

    #[test]
    fn every_predecessor_and_platform_gate_is_required() {
        let complete = IntegrationEvidence {
            k2_memory_runtime: true,
            k2_trap_scheduler_runtime: true,
            k3_process_runtime: true,
            k3_abi_security_runtime: true,
            k4_smp_teardown_runtime: true,
            k4_device_dma_runtime: true,
            k_service_runtime: true,
            k5_boot_authentication: true,
            k5_durable_anti_rollback: true,
            qemu_pc_matrix: true,
            qemu_q35_matrix: true,
            security_review: true,
            physical_hardware_acceptance: true,
        };
        assert!(complete.authorizes_k6_activation());

        let mut missing = complete;
        missing.k_service_runtime = false;
        assert!(!missing.authorizes_k6_activation());

        let mut missing = complete;
        missing.k5_boot_authentication = false;
        assert!(!missing.authorizes_k6_activation());

        let mut missing = complete;
        missing.k4_smp_teardown_runtime = false;
        assert!(!missing.authorizes_k6_activation());
    }

    #[test]
    fn default_boot_and_ownership_policy_is_conservative() {
        assert!(!DEFAULT_BOOT_PATH_MAY_CHANGE);
        assert!(!DUPLICATE_OWNERSHIP_MODELS_ALLOWED);
        assert!(!RELEASE_AUTHORIZED_BY_DEFAULT);
    }
}

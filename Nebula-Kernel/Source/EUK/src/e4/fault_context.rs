//! Validation of a raw page-fault report before any policy runs on it (F4).
//!
//! The exception stub hands over CR2, the error code, the faulting instruction pointer
//! and the privilege of the interrupted code. Those are untrusted until they have been
//! checked against each other: a context that contradicts itself is reported as
//! malformed rather than classified.
use super::{
    MAX_CPUS,
    canonical::{Half, half_of},
    permissions::Access,
};
use crate::e3::vm::{fault::PageFaultBits, geometry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaultContext {
    /// CR2.
    pub address: u64,
    pub error_code: u64,
    pub instruction_pointer: u64,
    /// True when the interrupted code ran at CPL 3.
    pub from_user: bool,
    pub cpu: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultContextError {
    BadCpu,
    NonCanonicalAddress,
    NonCanonicalInstructionPointer,
    /// Error-code bits this kernel does not know (only bits 0..=6 and 15 are defined).
    UnknownErrorBits,
    /// The error code's U/S bit disagrees with the interrupted privilege.
    PrivilegeMismatch,
    /// An instruction fetch that is also a write.
    FetchAndWrite,
    /// User code cannot be executing in the kernel half.
    UserCodeInKernelHalf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidFault {
    pub address: u64,
    pub page: u64,
    pub access: Access,
    pub bits: PageFaultBits,
    pub from_user: bool,
    pub instruction_pointer: u64,
    pub cpu: u8,
}

const DEFINED_BITS: u64 = 0x7f | (1 << 15);

impl FaultContext {
    pub fn validate(&self) -> Result<ValidFault, FaultContextError> {
        if (self.cpu as usize) >= MAX_CPUS {
            return Err(FaultContextError::BadCpu);
        }
        if !geometry::is_canonical(self.address) {
            return Err(FaultContextError::NonCanonicalAddress);
        }
        let ip_half = half_of(self.instruction_pointer)
            .map_err(|_| FaultContextError::NonCanonicalInstructionPointer)?;
        if self.error_code & !DEFINED_BITS != 0 {
            return Err(FaultContextError::UnknownErrorBits);
        }
        let bits = PageFaultBits::decode(self.error_code);
        if bits.user != self.from_user {
            return Err(FaultContextError::PrivilegeMismatch);
        }
        if bits.instruction && bits.write {
            return Err(FaultContextError::FetchAndWrite);
        }
        if self.from_user && ip_half == Half::Kernel {
            return Err(FaultContextError::UserCodeInKernelHalf);
        }
        let access = if bits.instruction {
            Access::Execute
        } else if bits.write {
            Access::Write
        } else {
            Access::Read
        };
        Ok(ValidFault {
            address: self.address,
            page: self.address & !(geometry::PAGE_SIZE - 1),
            access,
            bits,
            from_user: self.from_user,
            instruction_pointer: self.instruction_pointer,
            cpu: self.cpu,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(address: u64, code: u64, user: bool) -> FaultContext {
        FaultContext {
            address,
            error_code: code,
            instruction_pointer: 0x40_0000,
            from_user: user,
            cpu: 0,
        }
    }

    #[test]
    fn derives_access_and_page_from_the_error_code() {
        let v = ctx(0x1234_5678, 0b100, true).validate().unwrap();
        assert_eq!((v.access, v.page), (Access::Read, 0x1234_5000));
        assert_eq!(
            ctx(0x5000, 0b110, true).validate().unwrap().access,
            Access::Write
        );
        assert_eq!(
            ctx(0x5000, 0b10100, true).validate().unwrap().access,
            Access::Execute
        );
        assert!(ctx(0x5000, 0b111, true).validate().unwrap().bits.present);
    }

    #[test]
    fn contradictory_contexts_are_rejected() {
        assert_eq!(
            ctx(0x5000, 0b100, false).validate(),
            Err(FaultContextError::PrivilegeMismatch)
        );
        assert_eq!(
            ctx(0x5000, 0b000, true).validate(),
            Err(FaultContextError::PrivilegeMismatch)
        );
        assert_eq!(
            ctx(0x5000, 0b10110, true).validate(),
            Err(FaultContextError::FetchAndWrite)
        );
        assert_eq!(
            ctx(0x5000, 1 << 8, false).validate(),
            Err(FaultContextError::UnknownErrorBits)
        );
        assert!(
            ctx(0x5000, 1 << 15, false).validate().is_ok(),
            "SGX bit is defined"
        );
        assert_eq!(
            ctx(0x0000_8000_0000_0000, 0, false).validate(),
            Err(FaultContextError::NonCanonicalAddress)
        );
        let mut c = ctx(0x5000, 0b100, true);
        c.instruction_pointer = 0xffff_8000_0000_1000;
        assert_eq!(c.validate(), Err(FaultContextError::UserCodeInKernelHalf));
        c.instruction_pointer = 0x0000_9000_0000_0000;
        assert_eq!(
            c.validate(),
            Err(FaultContextError::NonCanonicalInstructionPointer)
        );
        c = ctx(0x5000, 0b100, true);
        c.cpu = MAX_CPUS as u8;
        assert_eq!(c.validate(), Err(FaultContextError::BadCpu));
    }

    #[test]
    fn kernel_mode_faults_may_run_in_the_kernel_half() {
        let mut c = ctx(0xffff_8000_0000_2000, 0b10, false);
        c.instruction_pointer = 0xffff_8000_0010_0000;
        assert_eq!(c.validate().unwrap().access, Access::Write);
    }
}

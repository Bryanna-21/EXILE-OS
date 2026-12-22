//! Backend-neutral low-level interrupt-controller operations.
#![allow(dead_code)]

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerKind {
    Pic8259,
    IoApic,
    LocalApic,
    Msi,
    Msix,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControllerCapabilities(u32);

impl ControllerCapabilities {
    pub const ACKNOWLEDGE: Self = Self(1 << 0);
    pub const MASK: Self = Self(1 << 1);
    pub const UNMASK: Self = Self(1 << 2);
    pub const ROUTE: Self = Self(1 << 3);

    pub const fn empty() -> Self {
        Self(0)
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerError {
    InvalidVector,
    InvalidIrq,
    NotInitialized,
    Unsupported,
    HardwareFault,
}

/// Shared low-level controller contract. Routing authorization and source-to-vector planning
/// remain in the policy layer; this trait covers only the hardware operations used by handlers.
pub trait InterruptController {
    fn kind(&self) -> ControllerKind;
    fn capabilities(&self) -> ControllerCapabilities;
    fn acknowledge(&mut self, vector: u8) -> Result<(), ControllerError>;

    fn mask_irq(&mut self, _irq: u8) -> Result<(), ControllerError> {
        Err(ControllerError::Unsupported)
    }

    fn unmask_irq(&mut self, _irq: u8) -> Result<(), ControllerError> {
        Err(ControllerError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct AckOnly;
    impl InterruptController for AckOnly {
        fn kind(&self) -> ControllerKind {
            ControllerKind::Pic8259
        }

        fn capabilities(&self) -> ControllerCapabilities {
            ControllerCapabilities::ACKNOWLEDGE
        }

        fn acknowledge(&mut self, _vector: u8) -> Result<(), ControllerError> {
            Ok(())
        }
    }

    #[test]
    fn controller_capabilities_are_explicit_and_unsupported_ops_fail_closed() {
        let mut controller = AckOnly;
        assert_eq!(controller.kind(), ControllerKind::Pic8259);
        assert!(
            controller
                .capabilities()
                .contains(ControllerCapabilities::ACKNOWLEDGE)
        );
        assert!(
            !controller
                .capabilities()
                .contains(ControllerCapabilities::MASK)
        );
        assert_eq!(controller.acknowledge(0x20), Ok(()));
        assert_eq!(controller.mask_irq(0), Err(ControllerError::Unsupported));
        assert_eq!(controller.unmask_irq(0), Err(ControllerError::Unsupported));
    }
}

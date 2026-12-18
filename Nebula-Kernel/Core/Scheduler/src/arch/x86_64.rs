//! x86-64 saved-context layouts and lossless register-frame translation.
//!
//! OMNI initial/suspended frame words:
//! [r15, r14, r13, r12, rbx, rbp, rflags, return_address]
//!
//! EUK initial frame words:
//! [r15, r14, r13, r12, rbp, rbx, return_address, sentinel]
//!
//! RFLAGS is deliberately carried separately because EUK's switch ABI leaves
//! interrupt-state ownership to its caller. Dropping it during conversion would
//! silently change OMNI's current interrupt semantics.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct OmniFrame {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub rbx: u64,
    pub rbp: u64,
    pub rflags: u64,
    pub return_address: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct EukFrame {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub rbp: u64,
    pub rbx: u64,
    pub return_address: u64,
    pub sentinel: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextBridge {
    pub frame: EukFrame,
    /// Must be restored by an outer interrupt-state adapter, never by the
    /// EUK register switch itself.
    pub saved_rflags: u64,
}

impl ContextBridge {
    pub const fn from_omni(frame: OmniFrame) -> Self {
        Self {
            frame: EukFrame {
                r15: frame.r15,
                r14: frame.r14,
                r13: frame.r13,
                r12: frame.r12,
                rbp: frame.rbp,
                rbx: frame.rbx,
                return_address: frame.return_address,
                sentinel: 0,
            },
            saved_rflags: frame.rflags,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_reorders_registers_without_losing_interrupt_state() {
        let omni = OmniFrame {
            r15: 0x15,
            r14: 0x14,
            r13: 0x13,
            r12: 0x12,
            rbx: 0x0b,
            rbp: 0x0d,
            rflags: 0x202,
            return_address: 0xfeed,
        };
        let bridge = ContextBridge::from_omni(omni);
        assert_eq!(
            bridge.frame,
            EukFrame {
                r15: 0x15,
                r14: 0x14,
                r13: 0x13,
                r12: 0x12,
                rbp: 0x0d,
                rbx: 0x0b,
                return_address: 0xfeed,
                sentinel: 0,
            }
        );
        assert_eq!(bridge.saved_rflags, 0x202);
    }

    #[test]
    fn bridge_preserves_interrupts_disabled_state() {
        let bridge = ContextBridge::from_omni(OmniFrame {
            r15: 0,
            r14: 0,
            r13: 0,
            r12: 0,
            rbx: 0,
            rbp: 0,
            rflags: 0x2,
            return_address: 1,
        });
        assert_eq!(bridge.saved_rflags & (1 << 9), 0);
    }

    #[test]
    fn frame_layouts_are_eight_words() {
        assert_eq!(core::mem::size_of::<OmniFrame>(), 8 * 8);
        assert_eq!(core::mem::size_of::<EukFrame>(), 8 * 8);
    }
}

//! x86-64 saved-context layouts and lossless register-frame translation.
//!
//! OMNI frame: [r15, r14, r13, r12, rbx, rbp, rflags, return_address]
//! EUK frame:  [r15, r14, r13, r12, rbp, rbx, return_address, sentinel]
//!
//! RFLAGS remains separate because EUK's switch ABI leaves interrupt-state
//! ownership to its caller. Dropping it would silently change OMNI semantics.
//! This module is also the single layout definition consumed by OMNI Batch 7.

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

impl OmniFrame {
    /// Construct the first stack frame expected by the OMNI assembly trampoline.
    pub const fn initial(
        hook_arg: u64,
        exit_hook: u64,
        arg: u64,
        entry: u64,
        trampoline: u64,
    ) -> Self {
        Self {
            r15: hook_arg,
            r14: exit_hook,
            r13: arg,
            r12: entry,
            rbx: 0,
            rbp: 0,
            rflags: 0x202,
            return_address: trampoline,
        }
    }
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
    /// Restored by an outer interrupt-state adapter, not by the EUK register switch.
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
        let bridge = ContextBridge::from_omni(OmniFrame {
            r15: 0x15,
            r14: 0x14,
            r13: 0x13,
            r12: 0x12,
            rbx: 0x0b,
            rbp: 0x0d,
            rflags: 0x202,
            return_address: 0xfeed,
        });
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
    fn frame_layouts_are_eight_words_with_assembly_offsets() {
        assert_eq!(core::mem::size_of::<OmniFrame>(), 8 * 8);
        assert_eq!(core::mem::offset_of!(OmniFrame, r15), 0);
        assert_eq!(core::mem::offset_of!(OmniFrame, r14), 8);
        assert_eq!(core::mem::offset_of!(OmniFrame, r13), 16);
        assert_eq!(core::mem::offset_of!(OmniFrame, r12), 24);
        assert_eq!(core::mem::offset_of!(OmniFrame, rbx), 32);
        assert_eq!(core::mem::offset_of!(OmniFrame, rbp), 40);
        assert_eq!(core::mem::offset_of!(OmniFrame, rflags), 48);
        assert_eq!(core::mem::offset_of!(OmniFrame, return_address), 56);
        assert_eq!(core::mem::size_of::<EukFrame>(), 8 * 8);
    }

    #[test]
    fn initial_frame_matches_omni_trampoline_register_contract() {
        let frame = OmniFrame::initial(0x15, 0x14, 0x13, 0x12, 0xfeed);
        assert_eq!(
            [frame.r15, frame.r14, frame.r13, frame.r12],
            [0x15, 0x14, 0x13, 0x12]
        );
        assert_eq!([frame.rbx, frame.rbp], [0, 0]);
        assert_eq!(frame.rflags, 0x202);
        assert_eq!(frame.return_address, 0xfeed);
    }
}

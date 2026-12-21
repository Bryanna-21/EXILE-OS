//! EUK compatibility re-exports for the shared Nebula x86-64 trap-frame ABI.
#![allow(dead_code)]

pub use crate::nebula_interrupt_contract::{
    PageFaultError, SelectorError, TrapFrame, FRAME_SIZE, GPR_COUNT, RFLAGS_DF, RFLAGS_IF,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered() -> TrapFrame {
        TrapFrame {
            r15: 1,
            r14: 2,
            r13: 3,
            r12: 4,
            r11: 5,
            r10: 6,
            r9: 7,
            r8: 8,
            rbp: 9,
            rdi: 10,
            rsi: 11,
            rdx: 12,
            rcx: 13,
            rbx: 14,
            rax: 15,
            vector: 16,
            error_code: 17,
            rip: 18,
            cs: 19,
            rflags: 20,
            rsp: 21,
            ss: 22,
        }
    }

    #[test]
    fn memory_image_is_22_ordered_qwords() {
        let f = numbered();
        let raw: [u64; 22] = unsafe { core::mem::transmute(f) };
        assert_eq!(raw, core::array::from_fn::<u64, 22, _>(|i| i as u64 + 1));
        assert_eq!(core::mem::size_of::<TrapFrame>(), FRAME_SIZE);
    }

    #[test]
    fn gprs_follow_push_order() {
        let g = numbered().gprs();
        assert_eq!(g.len(), GPR_COUNT);
        assert_eq!(g[0], 1, "r15 first");
        assert_eq!(g[14], 15, "rax last");
    }

    #[test]
    fn privilege_from_cs() {
        let mut f = TrapFrame::default();
        f.cs = 0x08;
        assert_eq!(f.privilege_level(), 0);
        assert!(!f.came_from_user());
        f.cs = 0x23;
        assert_eq!(f.privilege_level(), 3);
        assert!(f.came_from_user());
        f.cs = 0x2a; // RPL 2 is neither kernel nor user
        assert_eq!(f.privilege_level(), 2);
        assert!(!f.came_from_user());
    }

    #[test]
    fn interrupt_flag() {
        let mut f = TrapFrame::default();
        assert!(!f.interrupts_were_enabled());
        f.rflags = 0x202;
        assert!(f.interrupts_were_enabled());
        f.rflags = RFLAGS_DF;
        assert!(!f.interrupts_were_enabled());
    }

    #[test]
    fn vector_range() {
        let mut f = TrapFrame::default();
        f.vector = 255;
        assert_eq!(f.vector_u8(), Some(255));
        f.vector = 256;
        assert_eq!(f.vector_u8(), None);
        f.vector = u64::MAX;
        assert_eq!(f.vector_u8(), None);
    }

    #[test]
    fn page_fault_decode_each_bit() {
        let d = PageFaultError::decode;
        assert!(d(1).protection_violation && !d(1).write);
        assert!(d(2).write && !d(2).user);
        assert!(d(4).user);
        assert!(d(8).reserved_bit_set);
        assert!(d(0x10).instruction_fetch);
        assert!(d(0x20).protection_key);
        assert!(d(0x40).shadow_stack);
        assert!(d(0x8000).sgx);
        let none = d(0);
        assert!(
            !(none.protection_violation
                || none.write
                || none.user
                || none.reserved_bit_set
                || none.instruction_fetch
                || none.protection_key
                || none.shadow_stack
                || none.sgx)
        );
        // Typical user write to a not-present page.
        let e = d(0b110);
        assert!(!e.protection_violation && e.write && e.user);
    }

    #[test]
    fn page_fault_error_only_for_vector_14() {
        let mut f = TrapFrame::default();
        f.error_code = 0x2;
        for v in 0..=255u64 {
            f.vector = v;
            assert_eq!(f.page_fault_error().is_some(), v == 14, "vector {v}");
        }
    }

    #[test]
    fn selector_error_decode() {
        // index 5, GDT, not external: 5 << 3.
        let e = SelectorError::decode(5 << 3);
        assert_eq!(
            (e.index, e.idt, e.ldt, e.external),
            (5, false, false, false)
        );
        let e = SelectorError::decode((0x1fff << 3) | 0b111);
        assert_eq!(
            (e.index, e.idt, e.ldt, e.external),
            (0x1fff, true, true, true)
        );
        // Bits above the 16-bit selector error are ignored.
        assert_eq!(SelectorError::decode(0x1_0000_0000 | (3 << 3)).index, 3);
    }

    #[test]
    fn selector_error_only_for_vectors_10_to_13() {
        let mut f = TrapFrame::default();
        for v in 0..=255u64 {
            f.vector = v;
            assert_eq!(
                f.selector_error().is_some(),
                (10..=13).contains(&v),
                "vector {v}"
            );
        }
    }
}

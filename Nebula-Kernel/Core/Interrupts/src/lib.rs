//! Shared x86 exception metadata and IDT policy used by EUK and OMNI.
//! Gate encodings, trap-frame layouts, handler stubs, and hardware installation remain
//! backend-owned until their assembly and runtime contracts are migrated.
#![no_std]

#[cfg(test)]
extern crate std;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Fault,
    Trap,
    Abort,
    /// Not caused by the instruction stream (NMI).
    Interrupt,
    /// Fault or trap depending on the cause (#DB).
    FaultOrTrap,
    Reserved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExceptionInfo {
    pub vector: u8,
    pub mnemonic: &'static str,
    pub name: &'static str,
    pub class: Class,
    /// CPU pushes an error code for this vector. Other stubs must push a dummy zero.
    pub error_code: bool,
}

const fn e(
    vector: u8,
    mnemonic: &'static str,
    name: &'static str,
    class: Class,
    error_code: bool,
) -> ExceptionInfo {
    ExceptionInfo { vector, mnemonic, name, class, error_code }
}

/// Vectors 0..=31 per Intel SDM Vol. 3 and AMD APM Vol. 2.
pub const EXCEPTIONS: [ExceptionInfo; 32] = [
    e(0, "#DE", "Divide Error", Class::Fault, false),
    e(1, "#DB", "Debug", Class::FaultOrTrap, false),
    e(2, "NMI", "Non-Maskable Interrupt", Class::Interrupt, false),
    e(3, "#BP", "Breakpoint", Class::Trap, false),
    e(4, "#OF", "Overflow", Class::Trap, false),
    e(5, "#BR", "Bound Range Exceeded", Class::Fault, false),
    e(6, "#UD", "Invalid Opcode", Class::Fault, false),
    e(7, "#NM", "Device Not Available", Class::Fault, false),
    e(8, "#DF", "Double Fault", Class::Abort, true),
    e(9, "---", "Coprocessor Segment Overrun (legacy)", Class::Fault, false),
    e(10, "#TS", "Invalid TSS", Class::Fault, true),
    e(11, "#NP", "Segment Not Present", Class::Fault, true),
    e(12, "#SS", "Stack-Segment Fault", Class::Fault, true),
    e(13, "#GP", "General Protection", Class::Fault, true),
    e(14, "#PF", "Page Fault", Class::Fault, true),
    e(15, "---", "Reserved", Class::Reserved, false),
    e(16, "#MF", "x87 Floating-Point Exception", Class::Fault, false),
    e(17, "#AC", "Alignment Check", Class::Fault, true),
    e(18, "#MC", "Machine Check", Class::Abort, false),
    e(19, "#XM", "SIMD Floating-Point Exception", Class::Fault, false),
    e(20, "#VE", "Virtualization Exception", Class::Fault, false),
    e(21, "#CP", "Control Protection Exception", Class::Fault, true),
    e(22, "---", "Reserved", Class::Reserved, false),
    e(23, "---", "Reserved", Class::Reserved, false),
    e(24, "---", "Reserved", Class::Reserved, false),
    e(25, "---", "Reserved", Class::Reserved, false),
    e(26, "---", "Reserved", Class::Reserved, false),
    e(27, "---", "Reserved", Class::Reserved, false),
    e(28, "#HV", "Hypervisor Injection Exception", Class::Fault, false),
    e(29, "#VC", "VMM Communication Exception", Class::Fault, true),
    e(30, "#SX", "Security Exception", Class::Fault, true),
    e(31, "---", "Reserved", Class::Reserved, false),
];

pub fn exception_info(vector: u8) -> Option<&'static ExceptionInfo> {
    EXCEPTIONS.get(usize::from(vector))
}

/// True if the CPU pushes an error code for this exception vector.
pub const fn has_error_code(vector: u8) -> bool {
    (vector as usize) < EXCEPTIONS.len() && EXCEPTIONS[vector as usize].error_code
}

pub const IST_DOUBLE_FAULT: u8 = 1;
pub const IST_NMI: u8 = 2;
pub const IST_MACHINE_CHECK: u8 = 3;

/// IST slots reserved for exceptions that must not run on a possibly-corrupt stack.
pub fn default_ist(vector: u8) -> u8 {
    match vector {
        8 => IST_DOUBLE_FAULT,
        2 => IST_NMI,
        18 => IST_MACHINE_CHECK,
        _ => 0,
    }
}

/// Only #BP is reachable from ring 3 using a software INT instruction.
pub fn default_dpl(vector: u8) -> u8 {
    if vector == 3 { 3 } else { 0 }
}

/// Canonical x86-64 general-register and hardware exception frame.
///
/// Assembly stubs must push GPRs in the declared memory order (r15 first, rax last), followed
/// by vector, error code, and the CPU return frame. The EUK and OMNI stubs are checked against
/// this exact layout.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrapFrame {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rbp: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rbx: u64,
    pub rax: u64,
    pub vector: u64,
    pub error_code: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

pub const FRAME_SIZE: usize = 176;
pub const GPR_COUNT: usize = 15;
pub const TRAP_FRAME_SIZE: usize = FRAME_SIZE;
pub const RFLAGS_IF: u64 = 1 << 9;
pub const RFLAGS_DF: u64 = 1 << 10;

const _: () = assert!(core::mem::size_of::<TrapFrame>() == FRAME_SIZE);
const _: () = assert!(FRAME_SIZE % 16 == 0);
const _: () = assert!(core::mem::align_of::<TrapFrame>() == 8);
const _: () = assert!(core::mem::offset_of!(TrapFrame, r15) == 0);
const _: () = assert!(core::mem::offset_of!(TrapFrame, rax) == 112);
const _: () = assert!(core::mem::offset_of!(TrapFrame, vector) == 120);
const _: () = assert!(core::mem::offset_of!(TrapFrame, error_code) == 128);
const _: () = assert!(core::mem::offset_of!(TrapFrame, rip) == 136);
const _: () = assert!(core::mem::offset_of!(TrapFrame, cs) == 144);
const _: () = assert!(core::mem::offset_of!(TrapFrame, rflags) == 152);
const _: () = assert!(core::mem::offset_of!(TrapFrame, rsp) == 160);
const _: () = assert!(core::mem::offset_of!(TrapFrame, ss) == 168);

impl TrapFrame {
    pub const fn privilege_level(&self) -> u8 {
        (self.cs & 3) as u8
    }

    pub const fn came_from_user(&self) -> bool {
        self.privilege_level() == 3
    }

    /// Compatibility alias used by the OMNI dispatcher.
    pub const fn from_user(&self) -> bool {
        self.came_from_user()
    }

    pub const fn interrupts_were_enabled(&self) -> bool {
        self.rflags & RFLAGS_IF != 0
    }

    pub const fn vector_u8(&self) -> Option<u8> {
        if self.vector <= 255 { Some(self.vector as u8) } else { None }
    }

    pub const fn page_fault_error(&self) -> Option<PageFaultError> {
        if self.vector == 14 { Some(PageFaultError::decode(self.error_code)) } else { None }
    }

    pub const fn selector_error(&self) -> Option<SelectorError> {
        match self.vector {
            10..=13 => Some(SelectorError::decode(self.error_code)),
            _ => None,
        }
    }

    pub const fn gprs(&self) -> [u64; GPR_COUNT] {
        [
            self.r15, self.r14, self.r13, self.r12, self.r11, self.r10, self.r9, self.r8, self.rbp,
            self.rdi, self.rsi, self.rdx, self.rcx, self.rbx, self.rax,
        ]
    }
}

/// Decoded page-fault error code (Intel SDM Vol. 3, Figure 4-12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageFaultError {
    pub protection_violation: bool,
    pub write: bool,
    pub user: bool,
    pub reserved_bit_set: bool,
    pub instruction_fetch: bool,
    pub protection_key: bool,
    pub shadow_stack: bool,
    pub sgx: bool,
}

impl PageFaultError {
    pub const fn decode(code: u64) -> Self {
        Self {
            protection_violation: code & 1 != 0,
            write: code & (1 << 1) != 0,
            user: code & (1 << 2) != 0,
            reserved_bit_set: code & (1 << 3) != 0,
            instruction_fetch: code & (1 << 4) != 0,
            protection_key: code & (1 << 5) != 0,
            shadow_stack: code & (1 << 6) != 0,
            sgx: code & (1 << 15) != 0,
        }
    }
}

/// Decoded selector error code, pushed by #TS, #NP, #SS and selector-related #GP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectorError {
    pub external: bool,
    pub idt: bool,
    pub ldt: bool,
    pub index: u16,
}

impl SelectorError {
    pub const fn decode(code: u64) -> Self {
        Self {
            external: code & 1 != 0,
            idt: code & 2 != 0,
            ldt: code & 4 != 0,
            index: ((code >> 3) & 0x1fff) as u16,
        }
    }
}

/// Canonical x86-64 general-register and hardware exception frame.
///
/// Assembly stubs must push GPRs in the declared memory order (r15 first, rax last), followed
/// by vector, error code, and the CPU return frame. The EUK and OMNI stubs are checked against
/// this exact layout.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrapFrame {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rbp: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rbx: u64,
    pub rax: u64,
    pub vector: u64,
    pub error_code: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

pub const FRAME_SIZE: usize = 176;
pub const GPR_COUNT: usize = 15;
pub const TRAP_FRAME_SIZE: usize = FRAME_SIZE;
pub const RFLAGS_IF: u64 = 1 << 9;
pub const RFLAGS_DF: u64 = 1 << 10;

const _: () = assert!(core::mem::size_of::<TrapFrame>() == FRAME_SIZE);
const _: () = assert!(FRAME_SIZE % 16 == 0);
const _: () = assert!(core::mem::align_of::<TrapFrame>() == 8);
const _: () = assert!(core::mem::offset_of!(TrapFrame, r15) == 0);
const _: () = assert!(core::mem::offset_of!(TrapFrame, rax) == 112);
const _: () = assert!(core::mem::offset_of!(TrapFrame, vector) == 120);
const _: () = assert!(core::mem::offset_of!(TrapFrame, error_code) == 128);
const _: () = assert!(core::mem::offset_of!(TrapFrame, rip) == 136);
const _: () = assert!(core::mem::offset_of!(TrapFrame, cs) == 144);
const _: () = assert!(core::mem::offset_of!(TrapFrame, rflags) == 152);
const _: () = assert!(core::mem::offset_of!(TrapFrame, rsp) == 160);
const _: () = assert!(core::mem::offset_of!(TrapFrame, ss) == 168);

impl TrapFrame {
    pub const fn privilege_level(&self) -> u8 {
        (self.cs & 3) as u8
    }

    pub const fn came_from_user(&self) -> bool {
        self.privilege_level() == 3
    }

    /// Compatibility alias used by the OMNI dispatcher.
    pub const fn from_user(&self) -> bool {
        self.came_from_user()
    }

    pub const fn interrupts_were_enabled(&self) -> bool {
        self.rflags & RFLAGS_IF != 0
    }

    pub const fn vector_u8(&self) -> Option<u8> {
        if self.vector <= 255 { Some(self.vector as u8) } else { None }
    }

    pub const fn page_fault_error(&self) -> Option<PageFaultError> {
        if self.vector == 14 { Some(PageFaultError::decode(self.error_code)) } else { None }
    }

    pub const fn selector_error(&self) -> Option<SelectorError> {
        match self.vector {
            10..=13 => Some(SelectorError::decode(self.error_code)),
            _ => None,
        }
    }

    pub const fn gprs(&self) -> [u64; GPR_COUNT] {
        [
            self.r15, self.r14, self.r13, self.r12, self.r11, self.r10, self.r9, self.r8, self.rbp,
            self.rdi, self.rsi, self.rdx, self.rcx, self.rbx, self.rax,
        ]
    }
}

/// Decoded page-fault error code (Intel SDM Vol. 3, Figure 4-12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageFaultError {
    pub protection_violation: bool,
    pub write: bool,
    pub user: bool,
    pub reserved_bit_set: bool,
    pub instruction_fetch: bool,
    pub protection_key: bool,
    pub shadow_stack: bool,
    pub sgx: bool,
}

impl PageFaultError {
    pub const fn decode(code: u64) -> Self {
        Self {
            protection_violation: code & 1 != 0,
            write: code & (1 << 1) != 0,
            user: code & (1 << 2) != 0,
            reserved_bit_set: code & (1 << 3) != 0,
            instruction_fetch: code & (1 << 4) != 0,
            protection_key: code & (1 << 5) != 0,
            shadow_stack: code & (1 << 6) != 0,
            sgx: code & (1 << 15) != 0,
        }
    }
}

/// Decoded selector error code, pushed by #TS, #NP, #SS and selector-related #GP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectorError {
    pub external: bool,
    pub idt: bool,
    pub ldt: bool,
    pub index: u16,
}

impl SelectorError {
    pub const fn decode(code: u64) -> Self {
        Self {
            external: code & 1 != 0,
            idt: code & 2 != 0,
            ldt: code & 4 != 0,
            index: ((code >> 3) & 0x1fff) as u16,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_trap_frame_has_the_euk_gpr_push_order() {
        let frame = TrapFrame {
            r15: 1, r14: 2, r13: 3, r12: 4, r11: 5, r10: 6, r9: 7, r8: 8,
            rbp: 9, rdi: 10, rsi: 11, rdx: 12, rcx: 13, rbx: 14, rax: 15,
            vector: 16, error_code: 17, rip: 18, cs: 19, rflags: 20, rsp: 21, ss: 22,
        };
        let raw: [u64; 22] = unsafe { core::mem::transmute(frame) };
        assert_eq!(raw, core::array::from_fn::<u64, 22, _>(|i| i as u64 + 1));
        assert_eq!(frame.gprs()[0], 1);
        assert_eq!(frame.gprs()[14], 15);
        assert_eq!(core::mem::offset_of!(TrapFrame, vector), 120);
        assert_eq!(core::mem::offset_of!(TrapFrame, error_code), 128);
    }

    #[test]
    fn architectural_error_code_vectors_are_shared() {
        let actual: std::vec::Vec<u8> = EXCEPTIONS.iter()
            .filter(|info| info.error_code)
            .map(|info| info.vector)
            .collect();
        assert_eq!(actual, [8, 10, 11, 12, 13, 14, 17, 21, 29, 30]);
    }

    #[test]
    fn exception_policy_keeps_reserved_vectors_and_special_ist() {
        assert_eq!(exception_info(15).unwrap().class, Class::Reserved);
        assert_eq!(exception_info(31).unwrap().class, Class::Reserved);
        assert_eq!(default_ist(8), IST_DOUBLE_FAULT);
        assert_eq!(default_ist(2), IST_NMI);
        assert_eq!(default_ist(18), IST_MACHINE_CHECK);
        assert_eq!(default_dpl(3), 3);
        assert_eq!(default_dpl(14), 0);
    }
}

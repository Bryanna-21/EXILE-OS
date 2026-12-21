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

#[cfg(test)]
mod tests {
    use super::*;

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

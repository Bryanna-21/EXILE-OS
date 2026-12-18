//! Deliberate faults for the opt-in `--u4 --u4-probe=<name>` boot tests. Each runs only in a
//! build that asked for it, after the U4 preflight succeeded, and must end in a fatal
//! diagnosis; reaching the end of a probe is reported as a failure by the caller.
use core::arch::asm;

unsafe extern "C" {
    static __hh_text_start: u8;
    static __hh_rodata_start: u8;
}

static mut PROBE_DATA: [u8; 16] = [0; 16];

/// Write to read-only text.
#[cfg(euk_u4_probe_text_write)]
pub fn text_write() {
    // SAFETY: intentional fault; text is mapped R+X.
    unsafe { (core::ptr::addr_of!(__hh_text_start) as *mut u8).write_volatile(0) };
}

/// Write to read-only data.
#[cfg(euk_u4_probe_rodata_write)]
pub fn rodata_write() {
    // SAFETY: intentional fault; rodata is mapped R+NX.
    unsafe { (core::ptr::addr_of!(__hh_rodata_start) as *mut u8).write_volatile(0) };
}

/// Jump into NX data.
#[cfg(euk_u4_probe_data_exec)]
pub fn data_exec() {
    // SAFETY: intentional fault; the data page is NX.
    unsafe {
        let page = core::ptr::addr_of_mut!(PROBE_DATA) as *mut u8;
        page.write_volatile(0xC3); // `ret`: would return cleanly if NX were not enforced
        let f: extern "C" fn() = core::mem::transmute(page as usize);
        f();
    }
}

/// Dereference address 0.
#[cfg(euk_u4_probe_null)]
pub fn null_deref() {
    // SAFETY: intentional fault; the null page is unmapped.
    unsafe { (0usize as *const u8).read_volatile() };
}

/// General protection: load a non-canonical address through a segment-free instruction.
#[cfg(euk_u4_probe_gp)]
pub fn general_protection() {
    // SAFETY: intentional #GP via a non-canonical memory operand.
    unsafe { asm!("mov rax, 0x0000800000000000", "mov rax, [rax]", out("rax") _) };
}

/// Overflow the boot stack into its guard page by recursion.
#[cfg(euk_u4_probe_boot_overflow)]
#[inline(never)]
pub fn boot_overflow() {
    let mut buf = [0u8; 512];
    core::hint::black_box(&mut buf);
    boot_overflow();
    core::hint::black_box(&buf);
}

/// Silence unused-import/static warnings in builds with no probe selected.
pub fn touch() {
    // SAFETY: address-of only.
    unsafe {
        let _ = core::ptr::addr_of!(__hh_text_start);
        let _ = core::ptr::addr_of!(__hh_rodata_start);
        let _ = core::ptr::addr_of!(PROBE_DATA);
        asm!("", options(nomem, nostack, preserves_flags));
    }
}

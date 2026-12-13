//! Opt-in single-ELF ring-3 smoke runtime.
//!
//! This is a first hardware execution proof, not the complete K3 process service environment.
//! It loads a static ELF through G4 into a fresh D5 address space, activates that address space,
//! enters ring 3, and requires valid and invalid user-origin syscall/SYSRET round trips before QEMU success.
use core::sync::atomic::{AtomicU8, Ordering};

use crate::address_space::AddressSpace;
use crate::frame::TrapFrame;
use crate::g4::loader;
use crate::gdt::{USER_CODE, USER_DATA};
use crate::u2::boot_adapter::KernelFrames;
use crate::u3::hw::DirectPhys;
use crate::usermode::{
    HwUserMsr, SYSCALL_CPU, SyscallError, Sysno, USER_END, USER_START, UserError, build_user_frame,
    enter_user, install_syscall_hooks, program_syscall, syscall_entry_address,
};

const USER_ELF: &[u8] = include_bytes!("../../build/k3-ring3-user.elf");
const RETURN_MAGIC: u64 = 0x4B33_5F52_4554_5552;
const UNKNOWN_SYSCALL: u64 = 0xFFFF_FFFF;
static SYSCALL_STAGE: AtomicU8 = AtomicU8::new(0);

fn fail(reason: &str) -> ! {
    crate::serial("EUK: K3 ring3 FAIL: ");
    crate::serial(reason);
    crate::serial("\n");
    crate::finish(false)
}

fn syscall_failure(_error: UserError) -> ! {
    fail("invalid syscall return frame")
}

fn syscall_handler(frame: &mut TrapFrame) {
    if frame.cs != USER_CODE as u64
        || frame.ss != USER_DATA as u64
        || !(USER_START..USER_END).contains(&frame.rip)
        || !(USER_START..USER_END).contains(&frame.rsp)
    {
        fail("syscall did not originate from a validated user frame");
    }

    match frame.rax {
        n if n == Sysno::GetPid as u64 => {
            if SYSCALL_STAGE
                .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                fail("duplicate first syscall");
            }
            frame.rax = 42;
            crate::serial("EUK: K3 ring3 first syscall accepted\n");
        }
        UNKNOWN_SYSCALL => {
            if SYSCALL_STAGE
                .compare_exchange(1, 2, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                fail("unknown syscall arrived out of sequence");
            }
            frame.rax = SyscallError::NoSys as i64 as u64;
            crate::serial("EUK: K3 ring3 invalid syscall rejected\n");
        }
        n if n == Sysno::Yield as u64 => {
            if SYSCALL_STAGE.load(Ordering::Acquire) != 2 || frame.rdi != RETURN_MAGIC {
                fail("user did not validate syscall return values");
            }
            crate::serial("EUK: K3 ring3 syscall roundtrip ok\n");
            crate::finish(true);
        }
        _ => fail("unexpected user syscall"),
    }
}

/// # Safety
/// Called only after U2 has activated a kernel root with a valid upper-half template and U4 has
/// loaded a verified GDT/TSS/IDT. The H2 owner and frame adapter remain live in the caller scope.
pub fn run<const N: usize>(frames: &mut KernelFrames<'_, '_, 64, 64, N>, kernel_root: u64) -> ! {
    if USER_ELF.len() < 64 {
        fail("static user ELF missing or truncated");
    }

    let mut physical = DirectPhys;
    let mut space = match AddressSpace::new(&mut physical, frames, kernel_root) {
        Ok(space) => space,
        Err(_) => fail("D5 address-space creation"),
    };
    let image = match loader::load(USER_ELF, &mut space, &mut physical, frames) {
        Ok(image) => image,
        Err(_) => fail("G4 static ELF load"),
    };
    if image.loaded.entry < USER_START
        || image.loaded.entry >= USER_END
        || image.loaded.stack_top <= USER_START
        || image.loaded.stack_top > USER_END
        || space.mapped_pages() == 0
    {
        fail("loaded ELF entry/stack validation");
    }

    let bsp = crate::stacks::bsp_layout();
    let (_, kernel_stack_base, kernel_stack_len) = bsp.stacks[0];
    let kernel_stack_top = match kernel_stack_base.checked_add(kernel_stack_len) {
        Some(top) => top,
        None => fail("syscall kernel stack overflow"),
    };
    if SYSCALL_CPU.set_kernel_stack(kernel_stack_top).is_err() {
        fail("syscall kernel stack validation");
    }

    // The BIOS leaves the legacy 8259 PIC at vectors 0x08..0x0f. The user frame enables IF,
    // so entering ring 3 before remapping/masking the PIC can deliver IRQ0 as the #DF vector.
    // Keep interrupts disabled while remapping it above the exception range and masking all
    // sixteen lines; real IRQ delivery remains unavailable in this single-CPU smoke runtime.
    // SAFETY: ring 0, IF is still clear, U4 has loaded the IDT, and this opt-in runtime is the
    // sole owner of legacy PIC port access.
    let ports = unsafe { crate::pic::HwPorts::new() };
    let mut pic = crate::pic::Pic::with_default_base(ports);
    if pic.init().is_err() || pic.disable_all().is_err() {
        fail("legacy PIC remap and mask");
    }
    crate::serial("EUK: K3 legacy PIC remapped and all IRQ lines masked\\n");

    // SAFETY: U4 has installed the BSP GDT/TSS/IDT, the kernel stack is the same TSS.RSP0
    // stack, and this is a single-CPU opt-in test path.
    let mut msr = unsafe { HwUserMsr::new() };
    if program_syscall(&mut msr, syscall_entry_address(), SYSCALL_CPU.address()).is_err() {
        fail("SYSCALL MSR setup");
    }
    install_syscall_hooks(syscall_handler, syscall_failure);

    let frame = match build_user_frame(image.loaded.entry, image.loaded.stack_top, 0) {
        Ok(frame) => frame,
        Err(_) => fail("initial ring-3 frame validation"),
    };

    crate::serial("EUK: K3 static ELF loaded; mapped pages=");
    crate::hh::dec(space.mapped_pages() as u64);
    crate::serial("\nEUK: K3 activating isolated user CR3\n");

    // SAFETY: D5 copied the complete, verified kernel upper half from the live U2 root.
    // Kernel code, stack, syscall entry and U4 objects remain mapped in that upper half.
    unsafe { space.activate() };

    // SAFETY: U4 is armed; the user address space is active; SYSCALL_CPU and the matching
    // TSS.RSP0 stack are configured; program_syscall established the GS swap convention.
    match unsafe { enter_user(&frame) } {
        Ok(never) => match never {},
        Err(_) => fail("ring-3 entry rejected"),
    }
}

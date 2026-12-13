//! Opt-in single-ELF ring-3 syscall-dispatch and checked-usercopy smoke runtime.
use core::{
    mem::MaybeUninit,
    ptr,
    sync::atomic::{AtomicPtr, Ordering},
};

use crate::address_space::{Access, AddressSpace};
use crate::frame::TrapFrame;
use crate::g4::loader;
use crate::gdt::{USER_CODE, USER_DATA};
use crate::u2::boot_adapter::KernelFrames;
use crate::u3::hw::DirectPhys;
use crate::usermode::{
    build_user_frame, enter_user, handle_syscall, install_syscall_hooks, program_syscall,
    syscall_entry_address, FrameDisposition, HwUserMsr, SyscallError, SyscallHost, UserError,
    UserMemory, USER_END, USER_START, SYSCALL_CPU,
};

const USER_ELF: &[u8] = include_bytes!("../../build/k3-ring3-user.elf");
const EXPECTED_USER_MESSAGE: &[u8] = b"K3 usercopy syscall ok\\n";

struct D5UserMemory<'a> {
    space: &'a AddressSpace,
    physical: &'a mut DirectPhys,
}

impl UserMemory for D5UserMemory<'_> {
    fn check(&self, start: u64, len: u64, write: bool) -> Result<(), SyscallError> {
        let access = if write { Access::Write } else { Access::Read };
        self.space
            .validate_user_range(&*self.physical, start, len, access)
            .map_err(|_| SyscallError::Fault)
    }

    fn copy_from_user(&self, src: u64, dst: &mut [u8]) -> Result<(), SyscallError> {
        self.space
            .copy_from_user(&*self.physical, src, dst)
            .map_err(|_| SyscallError::Fault)
    }

    fn copy_to_user(&mut self, dst: u64, src: &[u8]) -> Result<(), SyscallError> {
        self.space
            .copy_to_user(&mut *self.physical, dst, src)
            .map_err(|_| SyscallError::Fault)
    }
}

struct K3SmokeHost {
    pid_calls: u8,
    write_calls: u8,
    yield_calls: u8,
}

impl K3SmokeHost {
    const fn new() -> Self {
        Self {
            pid_calls: 0,
            write_calls: 0,
            yield_calls: 0,
        }
    }
}

impl SyscallHost for K3SmokeHost {
    fn exit(&mut self, status: i32) {
        if status == 0 {
            crate::finish(true)
        } else {
            crate::finish(false)
        }
    }

    fn yield_now(&mut self) -> Result<(), SyscallError> {
        self.yield_calls = self.yield_calls.saturating_add(1);
        if self.write_calls == 1 && self.pid_calls >= 2 && self.yield_calls >= 2 {
            crate::serial("EUK: K3 ring3 syscall dispatcher roundtrip ok\\n");
            crate::finish(true);
        }
        Ok(())
    }

    fn sleep_ticks(&mut self, _ticks: u64) -> Result<(), SyscallError> {
        Err(SyscallError::NoSys)
    }

    fn getpid(&mut self) -> u64 {
        self.pid_calls = self.pid_calls.saturating_add(1);
        42
    }

    fn debug_write(&mut self, data: &[u8]) -> Result<usize, SyscallError> {
        if data != EXPECTED_USER_MESSAGE {
            return Err(SyscallError::Fault);
        }
        let message = core::str::from_utf8(data).map_err(|_| SyscallError::Fault)?;
        self.write_calls = self.write_calls.saturating_add(1);
        crate::serial("EUK: K3 syscall dispatcher/usercopy ok\\n");
        crate::serial(message);
        Ok(data.len())
    }
}

struct K3Context {
    space: *mut AddressSpace,
    physical: *mut DirectPhys,
    host: *mut K3SmokeHost,
}

// SYSCALL resets RSP to TSS.RSP0; long-lived state must not live in the interrupted boot frame.
static mut K3_SPACE: MaybeUninit<AddressSpace> = MaybeUninit::uninit();
static mut K3_PHYSICAL: MaybeUninit<DirectPhys> = MaybeUninit::uninit();
static mut K3_HOST: MaybeUninit<K3SmokeHost> = MaybeUninit::uninit();
static mut K3_CONTEXT: MaybeUninit<K3Context> = MaybeUninit::uninit();
static K3_CONTEXT_PTR: AtomicPtr<K3Context> = AtomicPtr::new(ptr::null_mut());

fn fail(reason: &str) -> ! {
    crate::serial("EUK: K3 ring3 FAIL: ");
    crate::serial(reason);
    crate::serial("\\n");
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

    let context_ptr = K3_CONTEXT_PTR.load(Ordering::Acquire);
    if context_ptr.is_null() {
        fail("K3 syscall context was not initialized");
    }

    // SAFETY: initialized before ring-3 entry, static for the life of the smoke test, and
    // accessed on one BSP with interrupts masked in the syscall entry path.
    let context = unsafe { &mut *context_ptr };
    let space = unsafe { &*context.space };
    let physical = unsafe { &mut *context.physical };
    let host = unsafe { &mut *context.host };
    let memory = D5UserMemory { space, physical };

    match handle_syscall(frame, host, &memory) {
        FrameDisposition::Return(_) => {}
        FrameDisposition::Exit(0) => crate::finish(true),
        FrameDisposition::Exit(_) => fail("user process exited with failure"),
        FrameDisposition::Kill(_) => {
            fail("D5 syscall dispatcher rejected user frame or memory")
        }
    }
}

/// # Safety
/// U2 must have activated a kernel root with a valid upper-half template; U4 must have installed
/// the verified GDT/TSS/IDT. The caller must retain H2 ownership and the frame adapter.
pub fn run<const N: usize>(
    frames: &mut KernelFrames<'_, '_, 64, 64, N>,
    kernel_root: u64,
) -> ! {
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

    let mapped_pages = space.mapped_pages();
    let bsp = crate::stacks::bsp_layout();
    let (_, kernel_stack_base, kernel_stack_len) = bsp.stacks[0];
    let kernel_stack_top = match kernel_stack_base.checked_add(kernel_stack_len) {
        Some(top) => top,
        None => fail("syscall kernel stack overflow"),
    };
    if SYSCALL_CPU.set_kernel_stack(kernel_stack_top).is_err() {
        fail("syscall kernel stack validation");
    }

    let mut msr = unsafe { HwUserMsr::new() };
    if program_syscall(&mut msr, syscall_entry_address(), SYSCALL_CPU.address()).is_err() {
        fail("SYSCALL MSR setup");
    }
    install_syscall_hooks(syscall_handler, syscall_failure);

    // Move long-lived state into static kernel storage before SYSCALL can reuse the kernel stack.
    unsafe {
        let space_slot = ptr::addr_of_mut!(K3_SPACE);
        (*space_slot).write(space);
        let physical_slot = ptr::addr_of_mut!(K3_PHYSICAL);
        (*physical_slot).write(physical);
        let host_slot = ptr::addr_of_mut!(K3_HOST);
        (*host_slot).write(K3SmokeHost::new());
        let context_slot = ptr::addr_of_mut!(K3_CONTEXT);
        (*context_slot).write(K3Context {
            space: (*space_slot).as_mut_ptr(),
            physical: (*physical_slot).as_mut_ptr(),
            host: (*host_slot).as_mut_ptr(),
        });
        K3_CONTEXT_PTR.store((*context_slot).as_mut_ptr(), Ordering::Release);
    }

    let frame = match build_user_frame(image.loaded.entry, image.loaded.stack_top, 0) {
        Ok(frame) => frame,
        Err(_) => fail("initial ring-3 frame validation"),
    };

    crate::serial("EUK: K3 static ELF loaded; mapped pages=");
    crate::hh::dec(mapped_pages as u64);
    crate::serial("\\nEUK: K3 activating isolated user CR3\\n");

    let context_ptr = K3_CONTEXT_PTR.load(Ordering::Acquire);
    if context_ptr.is_null() {
        fail("K3 context pointer lost before CR3 activation");
    }

    // SAFETY: D5 copied the complete verified kernel upper half from the live U2 root.
    unsafe { (*(*context_ptr).space).activate() };
    // SAFETY: U4 is armed, the isolated user root is active, and TSS.RSP0/SYSCALL MSRs agree.
    match unsafe { enter_user(&frame) } {
        Ok(never) => match never {},
        Err(_) => fail("ring-3 entry rejected"),
    }
}

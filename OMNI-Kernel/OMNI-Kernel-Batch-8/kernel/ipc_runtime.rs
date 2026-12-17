//! Bare-metal adapter joining Batch 11 IPC to the Batch 8 x86-64 address spaces.
//!
//! User copies are performed only after Batch 7 address-space permission checks. This
//! backend walks the installed user page tables, requires USER on every translation
//! (and WRITE for output), and copies one page fragment at a time through the kernel's
//! identity-mapped physical-memory window. No user virtual address is dereferenced directly.

use core::cmp::min;
use core::sync::atomic::Ordering;

use omni10::abi::AbiMode;
use omni11::sys::IpcKernel;
use omni8::frames::CEILING;
use omni8::paging::{translate, PAGE_SIZE};
use omni_kernel7::syscall::{Kernel, SyscallFrame};
use omni_kernel7::uaccess::UserBacking;

use super::{Identity, USER_ROOT};

pub(super) struct PhysicalUserBacking;

impl PhysicalUserBacking {
    fn root_for(space: u16) -> Option<u64> {
        if space != 1 {
            return None;
        }
        let root = USER_ROOT.load(Ordering::Acquire);
        (root != 0).then_some(root)
    }

    fn read_bytes(space: u16, addr: u64, out: &mut [u8]) -> bool {
        let Some(root) = Self::root_for(space) else { return false };
        let mut copied = 0usize;
        while copied < out.len() {
            let Some(va) = addr.checked_add(copied as u64) else { return false };
            let Some(t) = translate(&Identity, root, va) else { return false };
            if !t.user || t.phys >= CEILING {
                return false;
            }
            let page_left = (PAGE_SIZE - (va & (PAGE_SIZE - 1))) as usize;
            let n = min(page_left, out.len() - copied);
            if t.phys.checked_add(n as u64).is_none_or(|end| end > CEILING) {
                return false;
            }
            // SAFETY: translation proves a present user mapping; the physical range is
            // below the boot identity-map ceiling and Batch 7 checked the virtual range.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    t.phys as *const u8,
                    out.as_mut_ptr().add(copied),
                    n,
                );
            }
            copied += n;
        }
        true
    }

    fn write_bytes(space: u16, addr: u64, data: &[u8]) -> bool {
        let Some(root) = Self::root_for(space) else { return false };
        let mut copied = 0usize;
        while copied < data.len() {
            let Some(va) = addr.checked_add(copied as u64) else { return false };
            let Some(t) = translate(&Identity, root, va) else { return false };
            if !t.user || !t.write || t.phys >= CEILING {
                return false;
            }
            let page_left = (PAGE_SIZE - (va & (PAGE_SIZE - 1))) as usize;
            let n = min(page_left, data.len() - copied);
            if t.phys.checked_add(n as u64).is_none_or(|end| end > CEILING) {
                return false;
            }
            // SAFETY: translation proves a present user-writable mapping; Batch 7 checked
            // the complete virtual range and the physical window is identity mapped.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    data.as_ptr().add(copied),
                    t.phys as *mut u8,
                    n,
                );
            }
            copied += n;
        }
        true
    }
}

impl UserBacking for PhysicalUserBacking {
    fn read(&self, space: u16, addr: u64, out: &mut [u8]) -> bool {
        Self::read_bytes(space, addr, out)
    }

    fn write(&self, space: u16, addr: u64, data: &[u8]) -> bool {
        Self::write_bytes(space, addr, data)
    }
}

pub(super) static BACKING: PhysicalUserBacking = PhysicalUserBacking;
pub(super) static KERNEL: Kernel = Kernel::new(&BACKING, false);
pub(super) static IPC: IpcKernel<'static> = IpcKernel::new(&KERNEL, &BACKING);

/// Adapter called by Batch 7's SYSCALL entry stub after dispatcher registration.
///
/// # Safety
/// frame must be the valid, exclusively owned frame built by the SYSCALL entry stub.
pub(super) unsafe extern "C" fn dispatch(frame: *mut SyscallFrame) {
    if frame.is_null() {
        return;
    }
    // SAFETY: guaranteed by this function's caller contract.
    IPC.syscall(AbiMode::Omni, unsafe { &mut *frame });
}

//! Mission F3 opt-in kernel self-test (cfg `euk_vm_selftest`).
//!
//! The initial run() builds, audits, fault-injects and tears down a hardware-backed
//! inactive root through the shared engine in e3::vm::mission_f::hw_selftest. It
//! records CR3 before and after and uses a recording-only TLB.
//!
//! The separate run_active() path is enabled only with --high-half --vm-selftest.
//! After U2 activation it installs the verified U2 supervisor kernel/identity entries
//! in an E3 root, loads that root into CR3, exercises a user mapping with local INVLPG,
//! restores U2 CR3, then tears down. Both paths are BSP-only; no SMP shootdown is claimed.
//!
//! Serial contract (a QEMU run is the only thing that can validate it):
//!   `EUK VM: selftest start`, `EUK VM STAGE <name> ok` per stage,
//!   `EUK VM: CR3 unchanged`, then `EUK VM OK checks=<n> stages=<n> sweep=<points>` — or
//!   `EUK VM FAIL: <stage>: <check>` followed by the kernel's normal failure exit.
use crate::e3::vm::{
    mission_f::hw_selftest::{self, Stage, Window},
    space::VmConfig,
};
use crate::frame_alloc::FrameAllocator;
use core::arch::asm;

/// Frames handed out by the allocator all lie at or above the 16 MiB bootstrap
/// prefix and below the identity-mapped ceiling, so this window covers them.
const WINDOW_START: u64 = 16 * 1024 * 1024;
/// Table/lease capacity and mapping capacity of the kernel profile. The full-size
/// VM does not fit the 64 KiB boot stack, so the kernel profile is small and skips
/// the 2 MiB split stage (host tests run the full profile).
const K: usize = 16;
const M: usize = 24;
/// Software ceiling on mappable physical addresses for borrowed targets (never
/// dereferenced); 2^36 = 64 GiB.
const PHYS_BITS: u8 = 36;
/// Every fault-injection point is exercised (stride 1). The sweep only touches the
/// VM's own frames and a handful of borrowed targets; its cost under QEMU is
/// measured by `boot_test.py`, not assumed.
const SWEEP_STRIDE: usize = 1;

fn read_cr3() -> u64 {
    let v: u64;
    // SAFETY: reading CR3 at CPL0 has no side effects.
    unsafe {
        asm!("mov {}, cr3", out(reg) v, options(nomem, nostack, preserves_flags));
    }
    v
}

fn decimal(mut n: u32, buf: &mut [u8; 10]) -> &str {
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    // The bytes are ASCII digits.
    core::str::from_utf8(&buf[i..]).unwrap_or("?")
}

pub fn run<const R: usize, const A: usize>(frames: &mut FrameAllocator<R, A>, map_limit: u64) {
    crate::serial("EUK VM: selftest start\n");
    // SAFETY: CPUID is available on every x86-64 CPU; detect bounds its leaves.
    let nx = unsafe { crate::cpu::CpuInfo::detect() }
        .is_some_and(|i| i.features.has(crate::cpu::Feature::Nx));
    #[cfg(fault_vm_selftest)]
    let nx = {
        // Deliberate failure path: claim no NX support so the engine cannot build
        // its non-executable mappings and must report a failure.
        let _ = nx;
        false
    };
    let cfg = VmConfig::new(nx, PHYS_BITS);
    let cr3_before = read_cr3();
    // SAFETY: the bootstrap page tables identity-map [0, map_limit) writable
    // (the same premise as `IdentityMapper::new(MAP_LIMIT)` for the heap). The
    // window is only touched at frames the allocator has handed to the VM.
    let window = unsafe {
        Window::new(
            WINDOW_START,
            map_limit - WINDOW_START,
            WINDOW_START as usize as *mut u8,
        )
    };
    let mut progress = |s: Stage| {
        crate::serial("EUK VM STAGE ");
        crate::serial(s.name());
        crate::serial(" ok\n");
    };
    let result = hw_selftest::run::<R, A, K, M>(frames, &window, cfg, SWEEP_STRIDE, &mut progress);
    let cr3_after = read_cr3();
    match result {
        Err(f) => {
            crate::serial("EUK VM FAIL: ");
            crate::serial(f.stage.name());
            crate::serial(": ");
            crate::serial(f.check);
            crate::serial("\n");
            crate::fail("vm selftest");
        }
        Ok(report) => {
            if cr3_before != cr3_after {
                crate::serial("EUK VM FAIL: cr3: active root changed\n");
                crate::fail("vm selftest cr3");
            }
            crate::serial("EUK VM: CR3 unchanged\n");
            let mut a = [0u8; 10];
            let mut b = [0u8; 10];
            crate::serial("EUK VM OK checks=");
            crate::serial(decimal(report.checks, &mut a));
            crate::serial(" stages=");
            crate::serial(decimal(u32::from(report.stages), &mut b));
            let mut c = [0u8; 10];
            crate::serial(" sweep=");
            crate::serial(decimal(report.sweep_points, &mut c));
            crate::serial("\n");
        }
    }
}

/// Exercises the E3 root through a real CR3 load after U2 has installed the
/// verified high-half kernel root. This is opt-in with --high-half --vm-selftest.
#[cfg(euk_high_half)]
pub fn run_active<const N: usize>(
    frames: &mut crate::u2::boot_adapter::KernelFrames<'_, '_, 64, 64, N>,
    kernel_root: u64,
    map_limit: u64,
) {
    use crate::{
        e3::vm::{
            h2_frame_source::H2FrameSource,
            mission_f::{hardware::MappedWindowBackend, mapped_window::MappedPhysicalWindow},
            space::{KernelRootTemplate, MapOwnership, PageTableVm},
            x86_64::LocalTlb,
        },
        h2::FrameOwner,
        page_perms::Perms,
        u2::cr3::{Cr3Port, HwCr3},
    };

    const TABLES: usize = 16;
    const MAPS: usize = 4;
    const USER_PROBE: u64 = 0x0000_0080_0000_1000;
    const VALUE: u64 = 0x4555_4b2d_4143_5449;

    let mut port = HwCr3;
    if crate::u2::cr3::root_of(port.read()) != kernel_root {
        crate::fail("E3 active selftest kernel root mismatch");
    }

    // U2 leaves a supervisor-only identity window and a complete shared kernel
    // half. The allocator only returns usable pages in this mapped window.
    // SAFETY: kernel_root is the active U2 root verified above; its identity window
    // maps the root page and the shared kernel page-table pages for this BSP test.
    let root_words = kernel_root as *const u64;
    // SAFETY: root_words points to the active, identity-mapped U2 PML4 page.
    let identity_entry = unsafe { core::ptr::read_volatile(root_words) };
    // SAFETY: all 256 upper PML4 entries are in the same active, identity-mapped page.
    let kernel_half =
        core::array::from_fn(|i| unsafe { core::ptr::read_volatile(root_words.add(256 + i)) });
    // SAFETY: the entries were read from the active U2 root above; the U2 root remains
    // owned by KernelFrames and its shared subtrees stay alive until this test returns.
    let template = match unsafe {
        KernelRootTemplate::from_active_root(kernel_root, identity_entry, kernel_half, map_limit)
    } {
        Ok(template) => template,
        Err(_) => crate::fail("E3 active selftest kernel template invalid"),
    };

    // SAFETY: U2 maps [WINDOW_START, map_limit) in the active identity window; this
    // bounded window is used only for the allocator's frames in that range.
    let window = unsafe {
        MappedPhysicalWindow::new(
            WINDOW_START,
            map_limit - WINDOW_START,
            WINDOW_START as usize as *mut u8,
        )
    }
    .unwrap_or_else(|_| crate::fail("E3 active selftest physical window"));
    // SAFETY: every H2-owned frame allocated by this source is inside the U2
    // identity window; no other CPU is online and interrupts remain disabled.
    let backend = unsafe { MappedWindowBackend::<TABLES>::new(window) };
    let source =
        H2FrameSource::<64, 64, N, TABLES>::new(frames.h2_memory_mut(), FrameOwner::PageTable);
    let config = VmConfig::new(true, PHYS_BITS);
    let mut vm =
        PageTableVm::<_, _, _, TABLES, MAPS>::new(source, backend, LocalTlb::new(), config)
            .unwrap_or_else(|_| crate::fail("E3 active selftest VM create"));

    vm.install_kernel_template(&template)
        .unwrap_or_else(|_| crate::fail("E3 active selftest kernel template install"));
    vm.audit()
        .unwrap_or_else(|_| crate::fail("E3 active selftest initial audit"));

    let lease = vm
        .allocate_frame()
        .unwrap_or_else(|_| crate::fail("E3 active selftest data frame"));
    let perms = Perms {
        read: true,
        write: true,
        execute: false,
        user: true,
    };
    vm.map_4k(
        USER_PROBE,
        lease.physical(),
        perms,
        MapOwnership::Owned(lease),
    )
    .unwrap_or_else(|_| crate::fail("E3 active selftest user mapping"));
    vm.audit()
        .unwrap_or_else(|_| crate::fail("E3 active selftest mapped audit"));

    crate::u2::cr3::validate_root(vm.root_physical(), map_limit)
        .unwrap_or_else(|_| crate::fail("E3 active selftest CR3 validation"));
    // SAFETY: the E3 root contains the verified shared U2 identity and kernel
    // mappings, and the test mapping is installed before loading it.
    unsafe { port.write(vm.root_physical()) };
    if crate::u2::cr3::root_of(port.read()) != vm.root_physical() {
        // SAFETY: kernel_root remains owned by U2 and is the verified fallback root.
        unsafe { port.write(kernel_root) };
        crate::fail("E3 active selftest CR3 load");
    }
    if vm.mark_root_loaded().is_err() {
        // SAFETY: kernel_root remains owned by U2 and is the verified fallback root.
        unsafe { port.write(kernel_root) };
        crate::fail("E3 active selftest loaded-root state");
    }

    // SAFETY: USER_PROBE is mapped by the active E3 root to lease, and the physical
    // alias is in the U2 identity window. The BSP is the only online CPU.
    let result = unsafe {
        let target = USER_PROBE as *mut u64;
        target.write_volatile(VALUE);
        let actual = target.read_volatile();
        let identity = lease.physical() as *const u64;
        let physical_alias = identity.read_volatile();
        actual == VALUE && physical_alias == VALUE
    };
    let unmapped = vm.unmap_4k(USER_PROBE).is_ok()
        && vm.translate(USER_PROBE).is_err()
        && vm.release_frame(lease).is_ok()
        && vm.audit().is_ok();

    // Always return to the verified kernel root before releasing any E3 tables.
    // SAFETY: kernel_root remains owned and mapped by U2 throughout this probe.
    unsafe { port.write(kernel_root) };
    if crate::u2::cr3::root_of(port.read()) != kernel_root {
        crate::fail("E3 active selftest kernel-root restore");
    }
    // SAFETY: the U2 root has been restored and read back above.
    if unsafe { vm.mark_root_unloaded() }.is_err() {
        crate::fail("E3 active selftest unloaded-root state");
    }
    if !result || !unmapped {
        crate::fail("E3 active selftest live mapping or unmap");
    }
    vm.teardown()
        .unwrap_or_else(|_| crate::fail("E3 active selftest teardown"));
    drop(vm);
    frames
        .audit_ownership()
        .unwrap_or_else(|_| crate::fail("E3 active selftest H2 ownership audit"));
    crate::serial("EUK VM: active E3 CR3 map/unmap OK\n");
}

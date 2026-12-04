//! Mission F3 opt-in kernel self-test (cfg `euk_vm_selftest`).
//!
//! Builds, operates, audits, fault-injects and tears down a hardware-backed but
//! INACTIVE address space using the real physical frame allocator and the real
//! identity window of the bootstrap page tables, through the shared engine in
//! `e3::vm::mission_f::hw_selftest`.
//!
//! It never writes CR3. CR3 is only READ, before and after, to prove the active
//! bootstrap root was not replaced. No invalidation instruction is executed (the
//! TLB dependency is the recording-only `InactiveRootTlb`). Interrupts stay
//! disabled; this runs on the BSP during boot, before any other CPU is started.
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

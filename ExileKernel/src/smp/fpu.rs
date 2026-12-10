//! FPU / SSE / XSAVE configuration and per-thread state (Mission C5).
//! SPDX-License-Identifier: Apache-2.0
//!
//! Policy:
//! * CR0: MP=1, EM=0, TS=0, NE=1. CR4: OSFXSR, OSXMMEXCPT, and OSXSAVE when XSAVE exists.
//! * XCR0 = x87 | SSE, SSE only. AVX and all extended vector state remain disabled until interrupt entry
//!   uses a complete XSAVE/XRSTOR frame; FXSAVE in entry.S preserves x87/SSE only. The first CPU to
//!   initialise publishes the plan; any CPU that cannot match it (different mode, XCR0 or area
//!   size) fails to come online instead of running with an incompatible state layout.
//! * Context switches save and restore *eagerly* (no TS/#NM trick), so one thread's registers
//!   can never be observed by another, on this CPU or after migrating to another CPU.
//! * New threads start from the clean state captured right after `fninit` + default MXCSR.
//! * Interrupt handlers are FPU-transparent: `entry.S` wraps `euk_trap_dispatch` in an
//!   FXSAVE/FXRSTOR pair (EUK_SMP builds), so Rust handler code may use SSE freely.
#[cfg(all(target_arch = "x86_64", not(test)))]
use super::SmpError;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

pub const FXSAVE_BYTES: usize = 512;
pub const XSAVE_HEADER_BYTES: usize = 64;
pub const XSAVE_SSE_BYTES: usize = FXSAVE_BYTES + XSAVE_HEADER_BYTES;
pub const FPU_AREA_BYTES: usize = 1024;

pub const XCR0_X87: u64 = 1 << 0;
pub const XCR0_SSE: u64 = 1 << 1;

pub const MXCSR_DEFAULT: u32 = 0x1F80;
pub const FCW_DEFAULT: u16 = 0x037F;
/// MXCSR bits that must be zero if the CPU reports no mask (Intel SDM: mask defaults to 0xFFBF).
pub const MXCSR_MASK_FALLBACK: u32 = 0xFFBF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpuError {
    NoSse,
    NoFxsr,
    AreaTooLarge(u32),
    AreaTooSmall(u32),
    /// This CPU's configuration differs from the one the first CPU published.
    Mismatch,
    InvalidState,
    InvalidRegister(usize),
    NotInitialised,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpuMode {
    Fxsave,
    Xsave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FpuPlan {
    pub mode: FpuMode,
    pub xcr0: u64,
    /// Bytes `save` writes; always `<= FPU_AREA_BYTES`.
    pub area: usize,
}

/// CPUID facts the planner needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FpuCaps {
    pub fxsr: bool,
    pub sse: bool,
    pub sse2: bool,
    pub xsave: bool,
    pub avx: bool,
    /// Leaf 0xD sub-leaf 0, EAX: XCR0 bits the CPU supports.
    pub xcr0_supported: u64,
}

impl FpuCaps {
    /// Decodes CPUID leaf 1 (ECX/EDX) and leaf 0xD sub-leaf 0 (EAX/EDX; zero if absent).
    pub fn from_cpuid(l1_ecx: u32, l1_edx: u32, l0d_eax: u32, l0d_edx: u32) -> Self {
        let xsave = l1_ecx & (1 << 26) != 0;
        Self {
            fxsr: l1_edx & (1 << 24) != 0,
            sse: l1_edx & (1 << 25) != 0,
            sse2: l1_edx & (1 << 26) != 0,
            xsave,
            avx: xsave && l1_ecx & (1 << 28) != 0,
            xcr0_supported: if xsave {
                (l0d_edx as u64) << 32 | l0d_eax as u64
            } else {
                0
            },
        }
    }
}

/// Chooses the configuration. `area_for(xcr0)` reports the XSAVE area size the CPU needs for an
/// XCR0 value (CPUID 0xD.0:EBX after enabling it); it is only called for XSAVE mode.
pub fn plan(caps: &FpuCaps, mut area_for: impl FnMut(u64) -> u32) -> Result<FpuPlan, FpuError> {
    if !caps.fxsr {
        return Err(FpuError::NoFxsr);
    }
    if !caps.sse || !caps.sse2 {
        return Err(FpuError::NoSse);
    }
    if !caps.xsave || caps.xcr0_supported & (XCR0_X87 | XCR0_SSE) != (XCR0_X87 | XCR0_SSE) {
        return Ok(FpuPlan {
            mode: FpuMode::Fxsave,
            xcr0: 0,
            area: FXSAVE_BYTES,
        });
    }
    let xcr0 = XCR0_X87 | XCR0_SSE;
    // Deliberately do not enable AVX yet. Interrupt entry currently uses FXSAVE/FXRSTOR,
    // which cannot preserve YMM upper halves. Enabling AVX here would corrupt interrupted
    // AVX-using code when a Rust interrupt handler executes. Keep the architectural state
    // contract to x87/SSE until entry.S gains an aligned XSAVE/XRSTOR frame.
    let size = area_for(xcr0);
    // AVX remains disabled until interrupt entry saves the complete extended state.
    let minimum = XSAVE_SSE_BYTES as u32;
    if size < minimum {
        return Err(FpuError::AreaTooSmall(size));
    }
    if size as usize > FPU_AREA_BYTES {
        return Err(FpuError::AreaTooLarge(size));
    }
    Ok(FpuPlan {
        mode: FpuMode::Xsave,
        xcr0,
        area: size as usize,
    })
}

/// Per-thread FPU state. 64-byte aligned as XSAVE requires.
#[repr(C, align(64))]
#[derive(Clone)]
pub struct FpuState {
    pub area: [u8; FPU_AREA_BYTES],
}

impl FpuState {
    pub const fn zeroed() -> Self {
        Self {
            area: [0; FPU_AREA_BYTES],
        }
    }

    /// Architectural reset image in FXSAVE layout (what `fninit` + default MXCSR produce).
    pub fn reset_image() -> Self {
        let mut s = Self::zeroed();
        s.area[0..2].copy_from_slice(&FCW_DEFAULT.to_le_bytes());
        s.area[24..28].copy_from_slice(&MXCSR_DEFAULT.to_le_bytes());
        s.area[28..32].copy_from_slice(&MXCSR_MASK_FALLBACK.to_le_bytes());
        s
    }

    pub fn mxcsr(&self) -> u32 {
        u32::from_le_bytes([self.area[24], self.area[25], self.area[26], self.area[27]])
    }
    pub fn set_mxcsr(&mut self, v: u32) {
        self.area[24..28].copy_from_slice(&v.to_le_bytes());
    }
    pub fn mxcsr_mask(&self) -> u32 {
        let m = u32::from_le_bytes([self.area[28], self.area[29], self.area[30], self.area[31]]);
        if m == 0 { MXCSR_MASK_FALLBACK } else { m }
    }
    /// XSAVE header XSTATE_BV (offset 512).
    pub fn xstate_bv(&self) -> u64 {
        u64::from_le_bytes(self.area[512..520].try_into().unwrap_or([0; 8]))
    }
    /// Reads one of the sixteen architectural XMM registers from an FXSAVE image.
    pub fn xmm(&self, n: usize) -> Result<[u8; 16], FpuError> {
        if n >= 16 {
            return Err(FpuError::InvalidRegister(n));
        }
        let offset = 160 + 16 * n;
        let mut value = [0; 16];
        value.copy_from_slice(&self.area[offset..offset + 16]);
        Ok(value)
    }

    /// Updates one of the sixteen architectural XMM registers in an FXSAVE image.
    pub fn set_xmm(&mut self, n: usize, value: [u8; 16]) -> Result<(), FpuError> {
        if n >= 16 {
            return Err(FpuError::InvalidRegister(n));
        }
        let offset = 160 + 16 * n;
        self.area[offset..offset + 16].copy_from_slice(&value);
        Ok(())
    }

    /// Rejects images that would fault (#GP) when restored.
    pub fn validate(&self, plan: &FpuPlan) -> Result<(), FpuError> {
        if self.mxcsr() & !self.mxcsr_mask() != 0 {
            return Err(FpuError::InvalidState);
        }
        if plan.mode == FpuMode::Xsave {
            if self.xstate_bv() & !plan.xcr0 != 0 {
                return Err(FpuError::InvalidState);
            }
            // XCOMP_BV (bit 63 = compacted) and the reserved header bytes must be zero: the
            // kernel uses the standard (non-compacted) format.
            if self.area[520..576].iter().any(|&b| b != 0) {
                return Err(FpuError::InvalidState);
            }
        }
        Ok(())
    }
}

// --- published plan ------------------------------------------------------------------------

static PLAN_MODE: AtomicU32 = AtomicU32::new(0); // 0 none, 1 fxsave, 2 xsave
static PLAN_XCR0: AtomicU64 = AtomicU64::new(0);
static PLAN_AREA: AtomicU32 = AtomicU32::new(0);

fn published_plan() -> Option<FpuPlan> {
    let mode = match PLAN_MODE.load(Ordering::Acquire) {
        1 => FpuMode::Fxsave,
        2 => FpuMode::Xsave,
        _ => return None,
    };
    Some(FpuPlan {
        mode,
        xcr0: PLAN_XCR0.load(Ordering::Acquire),
        area: PLAN_AREA.load(Ordering::Acquire) as usize,
    })
}

/// First caller publishes; later callers must match exactly.
fn publish_or_match(p: &FpuPlan) -> Result<(), FpuError> {
    let m = if p.mode == FpuMode::Xsave { 2 } else { 1 };
    match PLAN_MODE.compare_exchange(0, m, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => {
            PLAN_XCR0.store(p.xcr0, Ordering::Release);
            PLAN_AREA.store(p.area as u32, Ordering::Release);
            Ok(())
        }
        Err(_) => {
            // The winner stores xcr0/area right after the CAS; wait briefly for them.
            for _ in 0..1_000_000 {
                if PLAN_AREA.load(Ordering::Acquire) != 0 {
                    break;
                }
                core::hint::spin_loop();
            }
            if published_plan() == Some(*p) {
                Ok(())
            } else {
                Err(FpuError::Mismatch)
            }
        }
    }
}

#[cfg(test)]
pub fn reset_published_for_tests() {
    PLAN_MODE.store(0, Ordering::SeqCst);
    PLAN_XCR0.store(0, Ordering::SeqCst);
    PLAN_AREA.store(0, Ordering::SeqCst);
}

// --- hardware ------------------------------------------------------------------------------

/// FXSAVE into `s`.
///
/// # Safety
/// CR4.OSFXSR set, CR0.EM clear (true on every kernel CPU after boot); in user-mode host tests the
/// OS provides this.
#[cfg(target_arch = "x86_64")]
pub unsafe fn save_fx(s: &mut FpuState) {
    // SAFETY: `s` is 64-byte aligned and at least 512 bytes.
    unsafe {
        core::arch::asm!("fxsave64 [{}]", in(reg) s.area.as_mut_ptr(), options(nostack, preserves_flags))
    };
}

/// FXRSTOR from `s`.
///
/// # Safety
/// As `save_fx`, and `s` must be a valid image (`FpuState::validate`).
#[cfg(target_arch = "x86_64")]
pub unsafe fn restore_fx(s: &FpuState) {
    // SAFETY: as above.
    unsafe {
        core::arch::asm!("fxrstor64 [{}]", in(reg) s.area.as_ptr(), options(nostack, preserves_flags))
    };
}

/// XSAVE with `mask` (EDX:EAX).
///
/// # Safety
/// CR4.OSXSAVE set and `mask` a subset of XCR0.
#[cfg(target_arch = "x86_64")]
pub unsafe fn save_xs(s: &mut FpuState, mask: u64) {
    // SAFETY: caller contract; area is 64-byte aligned and >= the XSAVE size for `mask`.
    unsafe {
        core::arch::asm!("xsave64 [{}]", in(reg) s.area.as_mut_ptr(), in("eax") mask as u32,
            in("edx") (mask >> 32) as u32, options(nostack, preserves_flags));
    }
}

/// XRSTOR with `mask`.
///
/// # Safety
/// As `save_xs`, and `s` a valid standard-format image.
#[cfg(target_arch = "x86_64")]
pub unsafe fn restore_xs(s: &FpuState, mask: u64) {
    // SAFETY: caller contract.
    unsafe {
        core::arch::asm!("xrstor64 [{}]", in(reg) s.area.as_ptr(), in("eax") mask as u32,
            in("edx") (mask >> 32) as u32, options(nostack, preserves_flags));
    }
}

/// Saves the live state per the published plan.
///
/// # Safety
/// `init_this_cpu` ran on this CPU.
#[cfg(target_arch = "x86_64")]
pub unsafe fn save(s: &mut FpuState) -> Result<(), FpuError> {
    let p = published_plan().ok_or(FpuError::NotInitialised)?;
    // SAFETY: plan published implies the CPU was configured accordingly.
    unsafe {
        match p.mode {
            FpuMode::Fxsave => save_fx(s),
            FpuMode::Xsave => save_xs(s, p.xcr0),
        }
    }
    Ok(())
}

/// Loads `s` into the live registers. Refuses invalid images instead of faulting.
///
/// # Safety
/// `init_this_cpu` ran on this CPU.
#[cfg(target_arch = "x86_64")]
pub unsafe fn restore(s: &FpuState) -> Result<(), FpuError> {
    let p = published_plan().ok_or(FpuError::NotInitialised)?;
    s.validate(&p)?;
    // SAFETY: validated image, plan configured.
    unsafe {
        match p.mode {
            FpuMode::Fxsave => restore_fx(s),
            FpuMode::Xsave => restore_xs(s, p.xcr0),
        }
    }
    Ok(())
}

/// Context-switch helper: save `prev`, load `next`. If `next` is invalid, `prev` is still saved
/// and the error is returned with the live state unchanged.
///
/// # Safety
/// Interrupts disabled; `init_this_cpu` ran on this CPU.
#[cfg(target_arch = "x86_64")]
pub unsafe fn switch(prev: &mut FpuState, next: &FpuState) -> Result<(), FpuError> {
    // SAFETY: forwarded.
    unsafe {
        save(prev)?;
        restore(next)
    }
}

#[cfg(all(target_arch = "x86_64", not(test)))]
mod hw {
    use super::*;
    use crate::cpu::cpuid;

    fn read_cr0() -> u64 {
        let v: u64;
        // SAFETY: ring 0 read.
        unsafe {
            core::arch::asm!("mov {}, cr0", out(reg) v, options(nomem, nostack, preserves_flags))
        };
        v
    }
    fn read_cr4() -> u64 {
        let v: u64;
        // SAFETY: ring 0 read.
        unsafe {
            core::arch::asm!("mov {}, cr4", out(reg) v, options(nomem, nostack, preserves_flags))
        };
        v
    }

    /// Configures CR0/CR4/XCR0 on the calling CPU, validates compatibility with the published
    /// plan, and (first CPU only) captures the clean-state template.
    ///
    /// # Safety
    /// Ring 0, interrupts disabled, called once per CPU during its bring-up.
    pub unsafe fn init_this_cpu() -> Result<FpuPlan, SmpError> {
        // SAFETY: CPUID exists (verified by the bootstrap); leaf 0xD only read when XSAVE is set.
        let (l1, l0d) = unsafe {
            let l1 = cpuid(1, 0);
            let xs = l1.ecx & (1 << 26) != 0;
            (
                l1,
                if xs {
                    cpuid(0xD, 0)
                } else {
                    Default::default()
                },
            )
        };
        let caps = FpuCaps::from_cpuid(l1.ecx, l1.edx, l0d.eax, l0d.edx);
        // Registers first, so CPUID 0xD.0:EBX reflects the enabled XCR0.
        let mut cr0 = read_cr0();
        cr0 = (cr0 & !((1 << 2) | (1 << 3))) | (1 << 1) | (1 << 5);
        let mut cr4 = read_cr4() | (1 << 9) | (1 << 10);
        if caps.xsave {
            cr4 |= 1 << 18;
        }
        // SAFETY: ring 0; only FPU-related bits change.
        unsafe {
            core::arch::asm!("mov cr0, {}", in(reg) cr0, options(nomem, nostack));
            core::arch::asm!("mov cr4, {}", in(reg) cr4, options(nomem, nostack));
        }
        let p = plan(&caps, |xcr0| {
            // SAFETY: OSXSAVE is set above whenever this closure runs (XSAVE mode only).
            unsafe {
                core::arch::asm!("xsetbv", in("ecx") 0u32, in("eax") xcr0 as u32,
                    in("edx") (xcr0 >> 32) as u32, options(nomem, nostack, preserves_flags));
                cpuid(0xD, 0).ebx
            }
        })
        .map_err(|_| SmpError::Unsupported)?;
        publish_or_match(&p).map_err(|_| SmpError::InvalidState)?;
        // SAFETY: x87/SSE are enabled; fninit and ldmxcsr are always valid then.
        unsafe {
            core::arch::asm!("fninit", options(nomem, nostack));
            let m = MXCSR_DEFAULT;
            core::arch::asm!("ldmxcsr [{}]", in(reg) &m, options(nostack, readonly, preserves_flags));
        }
        Ok(p)
    }
}

#[cfg(all(target_arch = "x86_64", not(test)))]
pub use hw::init_this_cpu;

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(xsave: bool, avx: bool, supported: u64) -> FpuCaps {
        FpuCaps {
            fxsr: true,
            sse: true,
            sse2: true,
            xsave,
            avx,
            xcr0_supported: supported,
        }
    }

    #[test]
    fn cpuid_decoding() {
        let c = FpuCaps::from_cpuid(1 << 26 | 1 << 28, 1 << 24 | 1 << 25 | 1 << 26, 7, 0);
        assert!(c.fxsr && c.sse && c.sse2 && c.xsave && c.avx);
        assert_eq!(c.xcr0_supported, 7);
        // AVX bit without XSAVE is meaningless.
        let c = FpuCaps::from_cpuid(1 << 28, 1 << 24 | 1 << 25 | 1 << 26, 7, 0);
        assert!(!c.avx && !c.xsave && c.xcr0_supported == 0);
    }

    #[test]
    fn plan_without_xsave_uses_fxsave() {
        let p = plan(&caps(false, false, 0), |_| unreachable!()).unwrap();
        assert_eq!((p.mode, p.xcr0, p.area), (FpuMode::Fxsave, 0, 512));
    }

    #[test]
    fn plan_defers_avx_until_interrupt_entry_supports_xsave() {
        // Even AVX-capable CPUs stay on x87/SSE state: entry.S currently uses FXSAVE.
        let p = plan(&caps(true, true, 0xE7), |x| {
            assert_eq!(x, XCR0_X87 | XCR0_SSE);
            576
        })
        .unwrap();
        assert_eq!((p.mode, p.xcr0, p.area), (FpuMode::Xsave, 3, 576));
    }

    #[test]
    fn plan_sse_only_xsave() {
        let p = plan(&caps(true, false, 3), |x| {
            assert_eq!(x, 3);
            576
        })
        .unwrap();
        assert_eq!(p.xcr0, 3);
    }

    #[test]
    fn plan_rejects_bad_sizes_and_missing_features() {
        assert_eq!(
            plan(&caps(true, true, 7), |_| 2688),
            Err(FpuError::AreaTooLarge(2688))
        );
        assert_eq!(
            plan(&caps(true, true, 7), |_| 575),
            Err(FpuError::AreaTooSmall(575))
        );
        let mut c = caps(false, false, 0);
        c.sse2 = false;
        assert_eq!(plan(&c, |_| 0), Err(FpuError::NoSse));
        c = caps(false, false, 0);
        c.fxsr = false;
        assert_eq!(plan(&c, |_| 0), Err(FpuError::NoFxsr));
        // XSAVE advertised but x87/SSE state not supported by XCR0: fall back to FXSAVE.
        assert_eq!(
            plan(&caps(true, false, 1), |_| 0).unwrap().mode,
            FpuMode::Fxsave
        );
    }

    #[test]
    fn state_validation() {
        let fx = FpuPlan {
            mode: FpuMode::Fxsave,
            xcr0: 0,
            area: 512,
        };
        let xs = FpuPlan {
            mode: FpuMode::Xsave,
            xcr0: 7,
            area: 832,
        };
        let mut s = FpuState::reset_image();
        assert_eq!(s.validate(&fx), Ok(()));
        assert_eq!(s.validate(&xs), Ok(()));
        s.set_mxcsr(0x1F80 | (1 << 20)); // reserved bit set: would #GP on fxrstor
        assert_eq!(s.validate(&fx), Err(FpuError::InvalidState));
        let mut s = FpuState::reset_image();
        s.area[512] = 0x20; // XSTATE_BV asks for a component XCR0 does not enable
        assert_eq!(s.validate(&xs), Err(FpuError::InvalidState));
        s.area[512] = 0x07;
        assert_eq!(s.validate(&xs), Ok(()));
        s.area[527] = 0x80; // XCOMP_BV compaction bit
        assert_eq!(s.validate(&xs), Err(FpuError::InvalidState));
        // The same bytes are irrelevant to FXSAVE mode.
        assert_eq!(s.validate(&fx), Ok(()));
    }

    #[test]
    fn reset_image_uses_conservative_mxcsr_mask() {
        let mut state = FpuState::reset_image();
        assert_eq!(state.mxcsr_mask(), MXCSR_MASK_FALLBACK);

        let fx = FpuPlan {
            mode: FpuMode::Fxsave,
            xcr0: 0,
            area: FXSAVE_BYTES,
        };
        state.set_mxcsr(MXCSR_DEFAULT | (1 << 6)); // Reserved MXCSR bit.
        assert_eq!(state.validate(&fx), Err(FpuError::InvalidState));
    }

    #[test]
    fn layout() {
        assert_eq!(core::mem::align_of::<FpuState>(), 64);
        assert_eq!(core::mem::size_of::<FpuState>(), FPU_AREA_BYTES);
        let mut s = FpuState::zeroed();
        assert_eq!(s.set_xmm(3, [7; 16]), Ok(()));
        assert_eq!(s.xmm(3), Ok([7; 16]));
        assert_eq!(s.xmm(2), Ok([0; 16]));
        let mut header_before = [0u8; 64];
        header_before.copy_from_slice(&s.area[512..576]);
        assert_eq!(s.set_xmm(16, [9; 16]), Err(FpuError::InvalidRegister(16)));
        assert_eq!(s.xmm(16), Err(FpuError::InvalidRegister(16)));
        assert_eq!(&s.area[512..576], &header_before);
    }

    #[test]
    fn plan_publication_is_first_wins_and_must_match() {
        reset_published_for_tests();
        let a = FpuPlan {
            mode: FpuMode::Xsave,
            xcr0: 7,
            area: 832,
        };
        assert_eq!(publish_or_match(&a), Ok(()));
        assert_eq!(publish_or_match(&a), Ok(()));
        assert_eq!(
            publish_or_match(&FpuPlan {
                mode: FpuMode::Fxsave,
                xcr0: 0,
                area: 512
            }),
            Err(FpuError::Mismatch)
        );
        assert_eq!(
            publish_or_match(&FpuPlan {
                mode: FpuMode::Xsave,
                xcr0: 3,
                area: 576
            }),
            Err(FpuError::Mismatch)
        );
        reset_published_for_tests();
    }

    /// Real FXSAVE/FXRSTOR on the host CPU: state saved for one "thread" is restored exactly, and
    /// a clean thread does not see another's registers.
    ///
    /// Keep register setup, save/restore, and capture in one asm block. XMM registers are
    /// caller-saved under the host ABI, and FXRSTOR overwrites the complete SIMD register file.
    /// Declaring every XMM register as an output prevents the compiler from keeping live values
    /// in registers that this test changes.
    #[test]
    fn hardware_fxsave_roundtrip_isolates_threads() {
        // Keep register mutations and save/restore in one asm block. XMM registers are
        // caller-saved under the host ABI, so a Rust call between movups and fxsave64
        // would invalidate the test instead of testing FXSAVE.
        unsafe {
            let a_val: [u8; 16] = [0xAA; 16];
            let b_val: [u8; 16] = [0xBB; 16];
            let reset = FpuState::reset_image();
            let mut state_a = FpuState::zeroed();
            let mut state_b = FpuState::zeroed();
            let mut clean = FpuState::zeroed();
            let mut check = [0u8; 16];
            let mut original = FpuState::zeroed();

            core::arch::asm!(
                "fxsave64 [{original}]",
                "movups xmm5, [{a}]",
                "fxsave64 [{state_a}]",
                "fxrstor64 [{reset}]",
                "fxsave64 [{clean}]",
                "movups xmm5, [{b}]",
                "fxsave64 [{state_b}]",
                "fxrstor64 [{state_a}]",
                "movups [{check}], xmm5",
                "fxrstor64 [{original}]",
                original = in(reg) original.area.as_mut_ptr(),
                a = in(reg) a_val.as_ptr(),
                b = in(reg) b_val.as_ptr(),
                state_a = in(reg) state_a.area.as_mut_ptr(),
                state_b = in(reg) state_b.area.as_mut_ptr(),
                reset = in(reg) reset.area.as_ptr(),
                clean = in(reg) clean.area.as_mut_ptr(),
                check = in(reg) check.as_mut_ptr(),
                out("xmm0") _,
                out("xmm1") _,
                out("xmm2") _,
                out("xmm3") _,
                out("xmm4") _,
                out("xmm5") _,
                out("xmm6") _,
                out("xmm7") _,
                out("xmm8") _,
                out("xmm9") _,
                out("xmm10") _,
                out("xmm11") _,
                out("xmm12") _,
                out("xmm13") _,
                out("xmm14") _,
                out("xmm15") _,
                options(nostack, preserves_flags),
            );

            assert_eq!(state_a.xmm(5), Ok(a_val));
            assert_eq!(
                clean.xmm(5),
                Ok([0; 16]),
                "a fresh thread must not see A's xmm5"
            );
            assert_eq!(state_b.xmm(5), Ok(b_val));
            assert_eq!(check, a_val);
        }
    }
}

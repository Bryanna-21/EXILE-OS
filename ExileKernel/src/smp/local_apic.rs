//! Local APIC operation for SMP: IPIs, EOI, mode handling (Mission C5).
//! SPDX-License-Identifier: Apache-2.0
//!
//! Reuses the C3 `apic` module for MSR validation, mode selection and `LocalApic::init`; this
//! module adds what SMP needs on top: the interrupt command register (ICR) and a stateless,
//! per-CPU-safe access object usable from any CPU and from interrupt context.
//!
//! xAPIC: registers are MMIO at the APIC base, which lies above the 1 GiB bootstrap identity
//! map. `entry.S` (built with EUK_SMP) maps exactly that 2 MiB region uncached (PCD|PWT) and
//! exports its page-directory entry as `euk_lapic_pde`; [`window_mapped`] verifies that entry
//! before any register is touched, so an unmapped or cacheable window is refused, not accessed.
//! The ICR is two 32-bit writes (high = destination, then low = command).
//!
//! x2APIC: registers are MSRs (0x800 + offset/16); the ICR is a single 64-bit write to MSR 0x830
//! with the 32-bit destination in the upper half, and there is no delivery-status bit.
use super::SmpError;
#[cfg(all(target_arch = "x86_64", not(test)))]
use crate::apic::Msr;
use crate::apic::{self, ApicError, Mode};

pub const REG_ICR_LOW: u32 = 0x300;
pub const REG_ICR_HIGH: u32 = 0x310;
pub const REG_TIMER_INIT: u32 = 0x380;
pub const REG_TIMER_CUR: u32 = 0x390;
pub const REG_TIMER_DIV: u32 = 0x3E0;
pub const X2APIC_ICR_MSR: u32 = 0x830;

pub const ICR_PENDING: u32 = 1 << 12;
pub const ICR_LEVEL_ASSERT: u32 = 1 << 14;
pub const ICR_DM_FIXED: u32 = 0;
pub const ICR_DM_INIT: u32 = 5 << 8;
pub const ICR_DM_STARTUP: u32 = 6 << 8;
pub const ICR_SH_SELF: u32 = 1 << 18;
pub const ICR_SH_ALL_EXCL_SELF: u32 = 3 << 18;

/// Physical local-APIC MMIO window selected by firmware/QEMU.
#[cfg(euk_smp)]
pub const U2_LOCAL_APIC_MMIO_PHYS_BASE: u64 = 0xFEE0_0000;
/// Shared supervisor-only high-half alias inherited by every D5 process address space.
#[cfg(euk_smp)]
pub const U2_LOCAL_APIC_MMIO_VIRT_BASE: u64 = 0xFFFF_FF00_FEE0_0000;

/// Default architectural APIC base (what QEMU and almost all firmware use).
pub const DEFAULT_APIC_BASE: u64 = 0xFEE0_0000;
pub const XAPIC_WINDOW: usize = 0x1000;
/// 2 MiB page-directory entry flags required for the mapping: present, writable, page size,
/// write-through, cache-disable.
const PDE_REQUIRED: u64 = 0x1 | 0x2 | 0x8 | 0x10 | 0x80;
const ICR_SPIN_LIMIT: u32 = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A specific local APIC id.
    Apic(u32),
    SelfCpu,
    AllExcludingSelf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Fixed(u8),
    Init,
    /// SIPI; the argument is the 4 KiB page number of the entry point (address >> 12).
    Startup(u8),
}

/// Register access in one APIC mode. Implemented by the hardware accessor and by test fakes.
pub trait ApicAccess {
    fn mode(&self) -> Mode;
    fn read(&mut self, reg: u32) -> u32;
    fn write(&mut self, reg: u32, value: u32);
    /// Writes the full ICR (`dest` is meaningful unless a shorthand is in `low`).
    fn write_icr(&mut self, dest: u32, low: u32);
    /// xAPIC delivery-status bit; always false in x2APIC mode.
    fn icr_pending(&mut self) -> bool;
}

/// Encodes the low ICR word. Vectors below 0x10 are architecturally illegal for fixed delivery.
pub fn encode_icr(delivery: Delivery, target: Target) -> Result<u32, SmpError> {
    let mut low = match delivery {
        Delivery::Fixed(v) => {
            if v < 0x10 {
                return Err(SmpError::Unsupported);
            }
            ICR_DM_FIXED | ICR_LEVEL_ASSERT | v as u32
        }
        Delivery::Init => ICR_DM_INIT | ICR_LEVEL_ASSERT,
        Delivery::Startup(page) => ICR_DM_STARTUP | ICR_LEVEL_ASSERT | page as u32,
    };
    match target {
        Target::Apic(_) => {}
        Target::SelfCpu | Target::AllExcludingSelf => {
            // INIT/SIPI to "self" or a broadcast would reset or restart healthy CPUs.
            if !matches!(delivery, Delivery::Fixed(_)) {
                return Err(SmpError::Unsupported);
            }
            low |= if target == Target::SelfCpu {
                ICR_SH_SELF
            } else {
                ICR_SH_ALL_EXCL_SELF
            };
        }
    }
    Ok(low)
}

pub struct Lapic<A: ApicAccess> {
    acc: A,
}

impl<A: ApicAccess> Lapic<A> {
    pub fn new(acc: A) -> Self {
        Self { acc }
    }
    pub fn mode(&self) -> Mode {
        self.acc.mode()
    }
    #[cfg(test)]
    pub(crate) fn acc_writes(&self) -> Vec<(u32, u32)>
    where
        A: AsRef<fake::FakeApic>,
    {
        self.acc.as_ref().reg_writes.clone()
    }
    pub fn read(&mut self, reg: u32) -> u32 {
        self.acc.read(reg)
    }
    pub fn write(&mut self, reg: u32, v: u32) {
        self.acc.write(reg, v)
    }
    pub fn id(&mut self) -> u32 {
        let raw = self.acc.read(apic::REG_ID);
        match self.acc.mode() {
            Mode::XApic => raw >> 24,
            Mode::X2Apic => raw,
        }
    }
    /// Signals end of interrupt for the in-service vector.
    pub fn eoi(&mut self) {
        self.acc.write(apic::REG_EOI, 0);
    }

    fn wait_idle(&mut self) -> Result<(), SmpError> {
        for _ in 0..ICR_SPIN_LIMIT {
            if !self.acc.icr_pending() {
                return Ok(());
            }
            core::hint::spin_loop();
        }
        Err(SmpError::Timeout)
    }

    /// Sends one IPI. Waits (bounded) for the ICR to be idle before and after the write.
    pub fn send_ipi(&mut self, delivery: Delivery, target: Target) -> Result<(), SmpError> {
        let low = encode_icr(delivery, target)?;
        let dest = match target {
            Target::Apic(id) => {
                // 0xFF is the xAPIC broadcast id: never a unicast destination.
                if self.acc.mode() == Mode::XApic && id > 0xFE {
                    return Err(SmpError::BadCpu);
                }
                id
            }
            _ => 0,
        };
        self.wait_idle()?;
        self.acc.write_icr(dest, low);
        self.wait_idle()
    }
}

// --- hardware accessor ------------------------------------------------------------------------

/// Checks a 2 MiB page-directory entry maps `base` as uncached supervisor MMIO.
pub fn pde_maps_apic(pde: u64, base: u64) -> bool {
    pde & PDE_REQUIRED == PDE_REQUIRED
        && pde & 0x4 == 0 // supervisor only
        && (pde & 0x000F_FFFF_FFE0_0000) == (base & !0x1F_FFFF)
        && base & 0xFFF == 0
}

#[cfg(target_arch = "x86_64")]
unsafe extern "C" {
    /// Page-directory entry that maps the APIC window (defined in entry.S under EUK_SMP).
    static euk_lapic_pde: u64;
}

/// True if the APIC window at `base` is mapped uncached. Below 1 GiB the bootstrap identity map
/// (cacheable 2 MiB pages) would be wrong for MMIO, so only the dedicated window is accepted.
#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn window_mapped(base: u64) -> bool {
    if base != DEFAULT_APIC_BASE {
        return false;
    }
    // The U2 live root no longer identity-maps the kernel image containing the bootstrap PDE.
    // Its verified uncached MMIO mapping is authoritative after this release/acquire handoff.
    if U2_WINDOW_READY.load(Ordering::Acquire) {
        return true;
    }
    // SAFETY: before U2 activation, euk_lapic_pde is available in the bootstrap mapping.
    let pde = unsafe { core::ptr::read_volatile(&raw const euk_lapic_pde) };
    pde_maps_apic(pde, base)
}
#[cfg(any(test, not(target_arch = "x86_64")))]
pub fn window_mapped(_base: u64) -> bool {
    false
}

use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
static HW_MODE: AtomicU8 = AtomicU8::new(0);
static HW_BASE: AtomicU64 = AtomicU64::new(0);
// Set only after U2 has installed and verified the uncached APIC MMIO mapping in its live root.
static U2_WINDOW_READY: AtomicBool = AtomicBool::new(false);

/// Publishes the U2 APIC-window verification to the K4 hardware accessor.
pub fn mark_u2_window_ready() {
    U2_WINDOW_READY.store(true, Ordering::Release);
    // If the BSP APIC was initialized against the bootstrap identity alias, migrate the
    // published accessor to the shared kernel-half alias before any process CR3 is activated.
    #[cfg(euk_smp)]
    if HW_MODE.load(Ordering::Acquire) == 1 {
        HW_BASE.store(U2_LOCAL_APIC_MMIO_VIRT_BASE, Ordering::Release);
    }
}

/// Stateless accessor for the *calling CPU's* local APIC.
pub struct HwAccess {
    x2: bool,
    base: usize,
}

impl HwAccess {
    fn check(reg: u32) {
        // A register outside the 4 KiB window is a kernel bug; refuse rather than touch memory.
        assert!(
            reg < XAPIC_WINDOW as u32 && reg % 16 == 0,
            "APIC register out of window"
        );
    }
}

#[cfg(all(target_arch = "x86_64", not(test)))]
impl ApicAccess for HwAccess {
    fn mode(&self) -> Mode {
        if self.x2 { Mode::X2Apic } else { Mode::XApic }
    }
    fn read(&mut self, reg: u32) -> u32 {
        Self::check(reg);
        if self.x2 {
            // SAFETY: x2APIC mode is active on this CPU (hw() verified HW_MODE).
            unsafe { apic::HwMsr::new() }.rdmsr(0x800 + (reg >> 4)) as u32
        } else {
            // SAFETY: window_mapped() validated the mapping before HW_MODE was published.
            unsafe { core::ptr::read_volatile((self.base + reg as usize) as *const u32) }
        }
    }
    fn write(&mut self, reg: u32, value: u32) {
        Self::check(reg);
        if self.x2 {
            // SAFETY: as above.
            unsafe { apic::HwMsr::new() }.wrmsr(0x800 + (reg >> 4), value as u64)
        } else {
            // SAFETY: as above.
            unsafe { core::ptr::write_volatile((self.base + reg as usize) as *mut u32, value) }
        }
    }
    fn write_icr(&mut self, dest: u32, low: u32) {
        if self.x2 {
            // SAFETY: as above.
            unsafe { apic::HwMsr::new() }.wrmsr(X2APIC_ICR_MSR, ((dest as u64) << 32) | low as u64);
        } else {
            self.write(REG_ICR_HIGH, dest << 24);
            self.write(REG_ICR_LOW, low);
        }
    }
    fn icr_pending(&mut self) -> bool {
        !self.x2 && self.read(REG_ICR_LOW) & ICR_PENDING != 0
    }
}

#[cfg(any(test, not(target_arch = "x86_64")))]
impl ApicAccess for HwAccess {
    fn mode(&self) -> Mode {
        if self.x2 { Mode::X2Apic } else { Mode::XApic }
    }
    fn read(&mut self, _reg: u32) -> u32 {
        unreachable!("no local APIC hardware in host builds")
    }
    fn write(&mut self, _reg: u32, _value: u32) {
        unreachable!("no local APIC hardware in host builds")
    }
    fn write_icr(&mut self, _dest: u32, _low: u32) {
        unreachable!("no local APIC hardware in host builds")
    }
    fn icr_pending(&mut self) -> bool {
        unreachable!("no local APIC hardware in host builds")
    }
}

/// Accessor for the calling CPU's APIC; fails until [`init_this_cpu`] ran on the BSP.
pub fn hw() -> Result<Lapic<HwAccess>, SmpError> {
    let base = HW_BASE.load(Ordering::Acquire);
    match HW_MODE.load(Ordering::Acquire) {
        1 => Ok(Lapic::new(HwAccess {
            x2: false,
            base: base as usize,
        })),
        2 => Ok(Lapic::new(HwAccess { x2: true, base: 0 })),
        _ => Err(SmpError::InvalidState),
    }
}

pub fn hw_mode() -> Option<Mode> {
    match HW_MODE.load(Ordering::Acquire) {
        1 => Some(Mode::XApic),
        2 => Some(Mode::X2Apic),
        _ => None,
    }
}

fn map_err(e: ApicError) -> SmpError {
    match e {
        ApicError::NoApic | ApicError::X2apicUnsupported => SmpError::Unsupported,
        _ => SmpError::Hardware,
    }
}

/// Brings the calling CPU's local APIC up in `mode` (software-enable, all LVTs masked) and
/// returns its APIC id. On the BSP this also publishes the mode/base for [`hw`]; APs must use
/// the same mode.
///
/// # Safety
/// Ring 0, interrupts disabled, IDT loaded (spurious vector gate present). For xAPIC the window
/// must be mapped uncached (verified here); for x2APIC the CPU must advertise it (`select_mode`).
#[cfg(all(target_arch = "x86_64", not(test)))]
pub unsafe fn init_this_cpu(mode: Mode, base: u64, publish: bool) -> Result<u32, SmpError> {
    use crate::apic::{LocalApic, VolatileMmio, X2ApicRegs, XApicRegs};
    if let Some(m) = hw_mode() {
        if !publish && m != mode {
            return Err(SmpError::InvalidState);
        }
    }
    // Once U2 is active, process roots inherit the APIC device mapping from the shared
    // kernel half. Before that handoff, the bootstrap identity alias remains authoritative.
    #[cfg(euk_smp)]
    let register_base = if U2_WINDOW_READY.load(Ordering::Acquire) {
        U2_LOCAL_APIC_MMIO_VIRT_BASE
    } else {
        base
    };
    // SAFETY: ring 0 by contract; IA32_APIC_BASE exists on any CPU with an APIC.
    let mut msr = unsafe { apic::HwMsr::new() };
    apic::configure_msr(&mut msr, mode, Some(base)).map_err(map_err)?;
    match mode {
        Mode::XApic => {
            if !window_mapped(base) {
                return Err(SmpError::Unsupported);
            }
            // SAFETY: the selected alias is mapped uncached by the bootstrap or U2 template.
            #[cfg(euk_smp)]
            let mmio = unsafe { VolatileMmio::new(register_base as usize, XAPIC_WINDOW) };
            // Preserve the original default-profile address expression exactly.
            #[cfg(not(euk_smp))]
            let mmio = unsafe { VolatileMmio::new(base as usize, XAPIC_WINDOW) };
            LocalApic::new(XApicRegs(mmio))
                .init(crate::irq::SPURIOUS_VECTOR)
                .map_err(map_err)?;
        }
        Mode::X2Apic => {
            // SAFETY: as above.
            let regs = X2ApicRegs(unsafe { apic::HwMsr::new() });
            LocalApic::new(regs)
                .init(crate::irq::SPURIOUS_VECTOR)
                .map_err(map_err)?;
        }
    }
    if publish {
        #[cfg(euk_smp)]
        HW_BASE.store(register_base, Ordering::Release);
        #[cfg(not(euk_smp))]
        HW_BASE.store(base, Ordering::Release);
        HW_MODE.store(if mode == Mode::XApic { 1 } else { 2 }, Ordering::Release);
    }
    Ok(hw()?.id())
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    /// Records every register write; mimics both modes' ICR behaviour.
    pub struct FakeApic {
        pub mode: Mode,
        pub regs: std::collections::BTreeMap<u32, u32>,
        pub icr_writes: Vec<(u32, u32)>,
        pub reg_writes: Vec<(u32, u32)>,
        pub pending_polls: u32,
        pub stuck: bool,
    }
    impl FakeApic {
        pub fn new(mode: Mode) -> Self {
            Self {
                mode,
                regs: Default::default(),
                icr_writes: vec![],
                reg_writes: vec![],
                pending_polls: 0,
                stuck: false,
            }
        }
    }
    impl AsRef<FakeApic> for FakeApic {
        fn as_ref(&self) -> &FakeApic {
            self
        }
    }
    impl ApicAccess for FakeApic {
        fn mode(&self) -> Mode {
            self.mode
        }
        fn read(&mut self, reg: u32) -> u32 {
            *self.regs.get(&reg).unwrap_or(&0)
        }
        fn write(&mut self, reg: u32, v: u32) {
            self.reg_writes.push((reg, v));
            self.regs.insert(reg, v);
        }
        fn write_icr(&mut self, dest: u32, low: u32) {
            self.icr_writes.push((dest, low));
            // Simulate xAPIC split writes.
            if self.mode == Mode::XApic {
                self.regs.insert(REG_ICR_HIGH, dest << 24);
            }
        }
        fn icr_pending(&mut self) -> bool {
            if self.stuck {
                return true;
            }
            if self.pending_polls > 0 {
                self.pending_polls -= 1;
                return true;
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeApic;
    use super::*;

    #[test]
    fn icr_encoding() {
        assert_eq!(
            encode_icr(Delivery::Fixed(0xF0), Target::Apic(1)).unwrap(),
            0x4000 | 0xF0
        );
        assert_eq!(encode_icr(Delivery::Init, Target::Apic(1)).unwrap(), 0x4500);
        assert_eq!(
            encode_icr(Delivery::Startup(0x08), Target::Apic(1)).unwrap(),
            0x4608
        );
        assert_eq!(
            encode_icr(Delivery::Fixed(0xF3), Target::AllExcludingSelf).unwrap() & (3 << 18),
            3 << 18
        );
        assert_eq!(
            encode_icr(Delivery::Fixed(0xF1), Target::SelfCpu).unwrap() & (3 << 18),
            1 << 18
        );
    }

    #[test]
    fn illegal_icr_requests_are_refused() {
        assert_eq!(
            encode_icr(Delivery::Fixed(0x0F), Target::Apic(0)),
            Err(SmpError::Unsupported)
        );
        assert_eq!(
            encode_icr(Delivery::Init, Target::AllExcludingSelf),
            Err(SmpError::Unsupported)
        );
        assert_eq!(
            encode_icr(Delivery::Startup(8), Target::SelfCpu),
            Err(SmpError::Unsupported)
        );
    }

    #[test]
    fn xapic_ipi_writes_high_then_low() {
        let mut a = Lapic::new(FakeApic::new(Mode::XApic));
        a.send_ipi(Delivery::Fixed(0xF0), Target::Apic(3)).unwrap();
        let f = &a.acc;
        assert_eq!(f.icr_writes, vec![(3, 0x40F0)]);
        assert_eq!(f.regs[&REG_ICR_HIGH], 3 << 24);
    }

    #[test]
    fn x2apic_ipi_is_one_write_with_full_destination() {
        let mut a = Lapic::new(FakeApic::new(Mode::X2Apic));
        a.send_ipi(Delivery::Fixed(0xF2), Target::Apic(0x1234))
            .unwrap();
        assert_eq!(a.acc.icr_writes, vec![(0x1234, 0x40F2)]);
    }

    #[test]
    fn xapic_rejects_broadcast_and_wide_ids() {
        let mut a = Lapic::new(FakeApic::new(Mode::XApic));
        assert_eq!(
            a.send_ipi(Delivery::Fixed(0xF0), Target::Apic(0xFF)),
            Err(SmpError::BadCpu)
        );
        assert_eq!(
            a.send_ipi(Delivery::Fixed(0xF0), Target::Apic(0x100)),
            Err(SmpError::BadCpu)
        );
        assert!(a.acc.icr_writes.is_empty(), "nothing reached the hardware");
    }

    #[test]
    fn stuck_icr_times_out_without_writing() {
        let mut f = FakeApic::new(Mode::XApic);
        f.stuck = true;
        let mut a = Lapic::new(f);
        assert_eq!(
            a.send_ipi(Delivery::Fixed(0xF0), Target::Apic(1)),
            Err(SmpError::Timeout)
        );
        assert!(a.acc.icr_writes.is_empty());
    }

    #[test]
    fn busy_then_idle_icr_succeeds() {
        let mut f = FakeApic::new(Mode::XApic);
        f.pending_polls = 5;
        let mut a = Lapic::new(f);
        a.send_ipi(Delivery::Fixed(0xF1), Target::Apic(1)).unwrap();
        assert_eq!(a.acc.icr_writes.len(), 1);
    }

    #[test]
    fn id_and_eoi_follow_mode() {
        let mut x = FakeApic::new(Mode::XApic);
        x.regs.insert(apic::REG_ID, 5 << 24);
        let mut x = Lapic::new(x);
        assert_eq!(x.id(), 5);
        x.eoi();
        assert_eq!(x.acc.reg_writes.last(), Some(&(apic::REG_EOI, 0)));
        let mut y = FakeApic::new(Mode::X2Apic);
        y.regs.insert(apic::REG_ID, 0x1_0005);
        assert_eq!(Lapic::new(y).id(), 0x1_0005);
    }

    #[test]
    fn mmio_window_mapping_check() {
        let good = DEFAULT_APIC_BASE | PDE_REQUIRED;
        assert!(pde_maps_apic(good, DEFAULT_APIC_BASE));
        assert!(!pde_maps_apic(good & !0x10, DEFAULT_APIC_BASE), "cacheable");
        assert!(
            !pde_maps_apic(good & !0x1, DEFAULT_APIC_BASE),
            "not present"
        );
        assert!(
            !pde_maps_apic(good | 0x4, DEFAULT_APIC_BASE),
            "user accessible"
        );
        assert!(
            !pde_maps_apic(good & !0x80, DEFAULT_APIC_BASE),
            "not a 2 MiB page"
        );
        assert!(
            !pde_maps_apic(0xFEC0_0000 | PDE_REQUIRED, DEFAULT_APIC_BASE),
            "wrong frame"
        );
        assert!(
            !window_mapped(DEFAULT_APIC_BASE),
            "host never has the window"
        );
    }

    #[test]
    #[should_panic(expected = "out of window")]
    fn register_outside_window_is_refused() {
        HwAccess::check(0x1000);
    }
}

/// Interrupt controller view of the local APIC for the generic IRQ dispatcher (MSI / device
/// vectors delivered straight to a CPU). Stateless: it acts on the calling CPU's APIC.
pub struct LapicController;

impl crate::irq::InterruptController for LapicController {
    fn name(&self) -> &'static str {
        "local APIC (SMP)"
    }
    fn is_spurious(&mut self, vector: u8) -> bool {
        vector == crate::irq::SPURIOUS_VECTOR
    }
    fn eoi(&mut self, _vector: u8) {
        if let Ok(mut a) = hw() {
            a.eoi();
        }
    }
    fn mask(&mut self, _vector: u8) -> Result<(), crate::irq::ControllerError> {
        Err(crate::irq::ControllerError::Unsupported)
    }
    fn unmask(&mut self, _vector: u8) -> Result<(), crate::irq::ControllerError> {
        Err(crate::irq::ControllerError::Unsupported)
    }
}

//! MSI message construction and PCI capability programming (Mission C5).
//! SPDX-License-Identifier: Apache-2.0
//!
//! Scope: plain MSI, single vector, xAPIC-compatible format (8-bit physical destination).
//! MSI-X is detected and reported as unsupported; it is never claimed or programmed.
//!
//! Message (Intel SDM vol. 3, 10.11): address = 0xFEE0_0000 | dest_apic_id << 12 (RH=0, DM=0
//! physical); data = vector (fixed delivery, edge, assert).
//!
//! Safe ordering: enable = write address/data, set the multiple-message-enable field to 0 (one
//! vector), read everything back, and only then set the MSI enable bit and mask INTx in the
//! command register. Disable = clear the enable bit first, then restore INTx; the message is left
//! in place but inert. If a read-back fails the function leaves MSI disabled and reports it.
use crate::irq::{VectorClass, classify_vector};

pub const MSI_ADDR_BASE: u32 = 0xFEE0_0000;
pub const CAP_MSI: u8 = 0x05;
pub const CAP_MSIX: u8 = 0x11;
pub const CFG_COMMAND: u16 = 0x04;
pub const CFG_STATUS: u16 = 0x06;
pub const CFG_CAP_PTR: u16 = 0x34;
pub const CMD_INTX_DISABLE: u16 = 1 << 10;
pub const STATUS_CAP_LIST: u16 = 1 << 4;
const MAX_CAPS: usize = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsiError {
    /// Vector is not in the dynamic range (exception/legacy/reserved/spurious).
    BadVector,
    /// Destination APIC id does not name an online CPU, or needs the remappable format.
    BadDestination,
    NoCapabilityList,
    /// Capability list is malformed (loop, misaligned or out of range pointer).
    BadCapabilityList,
    NoMsi,
    /// Device has MSI-X only; not supported here.
    MsixOnly,
    ReadbackMismatch,
    AlreadyEnabled,
    NotEnabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MsiMessage {
    pub address: u64,
    pub data: u32,
}

/// Builds a message. `dest_ok(apic_id)` must say whether that id names an online CPU.
pub fn build_message(
    vector: u8,
    dest_apic_id: u32,
    dest_ok: impl Fn(u32) -> bool,
) -> Result<MsiMessage, MsiError> {
    if classify_vector(vector) != VectorClass::Dynamic {
        return Err(MsiError::BadVector);
    }
    if dest_apic_id > 0xFE || !dest_ok(dest_apic_id) {
        return Err(MsiError::BadDestination);
    }
    Ok(MsiMessage { address: (MSI_ADDR_BASE | dest_apic_id << 12) as u64, data: vector as u32 })
}

pub trait PciConfig {
    fn read8(&mut self, off: u16) -> u8;
    fn read16(&mut self, off: u16) -> u16;
    fn read32(&mut self, off: u16) -> u32;
    fn write8(&mut self, off: u16, v: u8);
    fn write16(&mut self, off: u16, v: u16);
    fn write32(&mut self, off: u16, v: u32);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MsiCap {
    pub offset: u16,
    pub is_64bit: bool,
    pub per_vector_mask: bool,
    /// Multiple-message capable field (log2 of vectors the device can use); we use 1.
    pub mmc: u8,
}

impl MsiCap {
    pub const fn control(&self) -> u16 {
        self.offset + 2
    }
    pub const fn addr_lo(&self) -> u16 {
        self.offset + 4
    }
    pub const fn addr_hi(&self) -> u16 {
        self.offset + 8
    }
    pub const fn data(&self) -> u16 {
        self.offset + if self.is_64bit { 12 } else { 8 }
    }
}

/// Walks the capability list (bounded, loop-safe) and returns the MSI capability.
pub fn find_msi<C: PciConfig>(cfg: &mut C) -> Result<MsiCap, MsiError> {
    if cfg.read16(CFG_STATUS) & STATUS_CAP_LIST == 0 {
        return Err(MsiError::NoCapabilityList);
    }
    let mut ptr = (cfg.read8(CFG_CAP_PTR) & 0xFC) as u16;
    let mut seen = [0u16; MAX_CAPS];
    let mut msix = false;
    for n in 0..MAX_CAPS {
        if ptr == 0 {
            return if msix { Err(MsiError::MsixOnly) } else { Err(MsiError::NoMsi) };
        }
        if ptr < 0x40 || ptr > 0xFC || seen[..n].contains(&ptr) {
            return Err(MsiError::BadCapabilityList);
        }
        seen[n] = ptr;
        let id = cfg.read8(ptr);
        if id == CAP_MSI {
            let ctl = cfg.read16(ptr + 2);
            return Ok(MsiCap {
                offset: ptr,
                is_64bit: ctl & (1 << 7) != 0,
                per_vector_mask: ctl & (1 << 8) != 0,
                mmc: ((ctl >> 1) & 7) as u8,
            });
        }
        if id == CAP_MSIX {
            msix = true;
        }
        ptr = (cfg.read8(ptr + 1) & 0xFC) as u16;
    }
    Err(MsiError::BadCapabilityList)
}

pub fn is_enabled<C: PciConfig>(cfg: &mut C, cap: &MsiCap) -> bool {
    cfg.read16(cap.control()) & 1 != 0
}

/// Programs and enables MSI (one vector) for the device behind `cfg`.
pub fn enable<C: PciConfig>(cfg: &mut C, cap: &MsiCap, msg: MsiMessage) -> Result<(), MsiError> {
    if is_enabled(cfg, cap) {
        return Err(MsiError::AlreadyEnabled);
    }
    if msg.address >> 32 != 0 && !cap.is_64bit {
        return Err(MsiError::BadDestination);
    }
    cfg.write32(cap.addr_lo(), msg.address as u32);
    if cap.is_64bit {
        cfg.write32(cap.addr_hi(), (msg.address >> 32) as u32);
    }
    cfg.write16(cap.data(), msg.data as u16);
    if cap.per_vector_mask {
        let mask_off = cap.data() + 4; // mask bits follow the (padded) data word
        cfg.write32(mask_off, 0);
    }
    // MME = 0 (one vector), enable stays clear until the read-back succeeds.
    let ctl = cfg.read16(cap.control()) & !((7 << 4) | 1);
    cfg.write16(cap.control(), ctl);
    let ok = cfg.read32(cap.addr_lo()) == msg.address as u32
        && (!cap.is_64bit || cfg.read32(cap.addr_hi()) == (msg.address >> 32) as u32)
        && cfg.read16(cap.data()) == msg.data as u16;
    if !ok {
        return Err(MsiError::ReadbackMismatch); // MSI stays disabled
    }
    cfg.write16(cap.control(), ctl | 1);
    if cfg.read16(cap.control()) & 1 == 0 {
        return Err(MsiError::ReadbackMismatch);
    }
    // MSI is live: stop the legacy INTx line so one event cannot arrive twice.
    let cmd = cfg.read16(CFG_COMMAND);
    cfg.write16(CFG_COMMAND, cmd | CMD_INTX_DISABLE);
    Ok(())
}

/// Disables MSI (enable bit first) and re-enables INTx.
pub fn disable<C: PciConfig>(cfg: &mut C, cap: &MsiCap) -> Result<(), MsiError> {
    if !is_enabled(cfg, cap) {
        return Err(MsiError::NotEnabled);
    }
    let ctl = cfg.read16(cap.control()) & !1;
    cfg.write16(cap.control(), ctl);
    if cfg.read16(cap.control()) & 1 != 0 {
        return Err(MsiError::ReadbackMismatch);
    }
    let cmd = cfg.read16(CFG_COMMAND);
    cfg.write16(CFG_COMMAND, cmd & !CMD_INTX_DISABLE);
    Ok(())
}

// --- hardware config access (PCI mechanism #1) ---------------------------------------------

#[cfg(all(target_arch = "x86_64", not(test)))]
pub struct PortPci {
    pub bus: u8,
    pub dev: u8,
    pub func: u8,
}

#[cfg(all(target_arch = "x86_64", not(test)))]
impl PortPci {
    fn addr(&self, off: u16) -> u32 {
        0x8000_0000 | (self.bus as u32) << 16 | (self.dev as u32 & 0x1F) << 11 | (self.func as u32 & 7) << 8 | (off as u32 & 0xFC)
    }
    fn select(&self, off: u16) {
        // SAFETY: standard PC config-mechanism ports; ring 0.
        unsafe { core::arch::asm!("out dx, eax", in("dx") 0xCF8u16, in("eax") self.addr(off), options(nomem, nostack, preserves_flags)) };
    }
}

#[cfg(all(target_arch = "x86_64", not(test)))]
impl PciConfig for PortPci {
    fn read8(&mut self, off: u16) -> u8 {
        self.select(off);
        let v: u8;
        // SAFETY: as above.
        unsafe { core::arch::asm!("in al, dx", in("dx") 0xCFCu16 + (off & 3), out("al") v, options(nomem, nostack, preserves_flags)) };
        v
    }
    fn read16(&mut self, off: u16) -> u16 {
        self.select(off);
        let v: u16;
        // SAFETY: as above.
        unsafe { core::arch::asm!("in ax, dx", in("dx") 0xCFCu16 + (off & 2), out("ax") v, options(nomem, nostack, preserves_flags)) };
        v
    }
    fn read32(&mut self, off: u16) -> u32 {
        self.select(off);
        let v: u32;
        // SAFETY: as above.
        unsafe { core::arch::asm!("in eax, dx", in("dx") 0xCFCu16, out("eax") v, options(nomem, nostack, preserves_flags)) };
        v
    }
    fn write8(&mut self, off: u16, v: u8) {
        self.select(off);
        // SAFETY: byte-width config access; the caller validates the register offset.
        unsafe { core::arch::asm!("out dx, al", in("dx") 0xCFCu16 + (off & 3), in("al") v, options(nomem, nostack, preserves_flags)) };
    }
    fn write16(&mut self, off: u16, v: u16) {
        self.select(off);
        // SAFETY: 16-bit write: never rewrites the neighbouring RW1C status half.
        unsafe { core::arch::asm!("out dx, ax", in("dx") 0xCFCu16 + (off & 2), in("ax") v, options(nomem, nostack, preserves_flags)) };
    }
    fn write32(&mut self, off: u16, v: u32) {
        self.select(off);
        // SAFETY: as above.
        unsafe { core::arch::asm!("out dx, eax", in("dx") 0xCFCu16, in("eax") v, options(nomem, nostack, preserves_flags)) };
    }
}

#[cfg(test)]
pub(crate) mod mock {
    use super::*;
    /// 256-byte config space with per-offset write masks (to model read-only bits).
    pub struct MockPci {
        pub b: [u8; 256],
        pub ro_addr: bool,
        pub log: Vec<(u16, u32)>,
    }
    impl MockPci {
        pub fn with_msi(is64: bool, pvm: bool) -> Self {
            let mut b = [0u8; 256];
            b[CFG_STATUS as usize] = STATUS_CAP_LIST as u8;
            b[0x34] = 0x50;
            // 0x50: power management cap -> 0x60 MSI
            b[0x50] = 0x01;
            b[0x51] = 0x60;
            b[0x60] = CAP_MSI;
            b[0x61] = 0;
            let ctl: u16 = (is64 as u16) << 7 | (pvm as u16) << 8 | 3 << 1; // MMC = 3
            b[0x62..0x64].copy_from_slice(&ctl.to_le_bytes());
            Self { b, ro_addr: false, log: vec![] }
        }
        fn rd(&self, off: u16, n: usize) -> u32 {
            let mut v = 0u32;
            for i in 0..n {
                v |= (self.b[off as usize + i] as u32) << (8 * i);
            }
            v
        }
        fn wr(&mut self, off: u16, n: usize, v: u32) {
            self.log.push((off, v));
            if self.ro_addr && off == 0x64 {
                return;
            }
            for i in 0..n {
                self.b[off as usize + i] = (v >> (8 * i)) as u8;
            }
        }
    }
    impl PciConfig for MockPci {
        fn read8(&mut self, o: u16) -> u8 {
            self.rd(o, 1) as u8
        }
        fn read16(&mut self, o: u16) -> u16 {
            self.rd(o, 2) as u16
        }
        fn read32(&mut self, o: u16) -> u32 {
            self.rd(o, 4)
        }
        fn write8(&mut self, o: u16, v: u8) {
            self.wr(o, 1, v as u32)
        }
        fn write16(&mut self, o: u16, v: u16) {
            self.wr(o, 2, v as u32)
        }
        fn write32(&mut self, o: u16, v: u32) {
            self.wr(o, 4, v)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::mock::MockPci;
    use super::*;

    #[test]
    fn message_layout() {
        let m = build_message(0x50, 3, |_| true).unwrap();
        assert_eq!(m.address, 0xFEE0_3000);
        assert_eq!(m.data, 0x50);
    }

    #[test]
    fn message_validation() {
        for v in [0u8, 0x20, 0x2F, 0x2F, 0xF0, 0xFE, 0xFF] {
            assert_eq!(build_message(v, 0, |_| true), Err(MsiError::BadVector), "vector {v:#x}");
        }
        assert!(build_message(0x30, 0, |_| true).is_ok());
        assert!(build_message(0xEF, 0, |_| true).is_ok());
        assert_eq!(build_message(0x50, 0, |_| false), Err(MsiError::BadDestination), "offline CPU");
        assert_eq!(build_message(0x50, 0xFF, |_| true), Err(MsiError::BadDestination), "broadcast");
        assert_eq!(build_message(0x50, 0x100, |_| true), Err(MsiError::BadDestination), "needs remapping");
    }

    #[test]
    fn finds_capability_through_the_list() {
        let mut p = MockPci::with_msi(true, true);
        let c = find_msi(&mut p).unwrap();
        assert_eq!((c.offset, c.is_64bit, c.per_vector_mask, c.mmc), (0x60, true, true, 3));
        assert_eq!(c.data(), 0x6C);
        let mut p = MockPci::with_msi(false, false);
        assert_eq!(find_msi(&mut p).unwrap().data(), 0x68);
    }

    #[test]
    fn malformed_lists_are_rejected() {
        let mut p = MockPci::with_msi(true, false);
        p.b[0x61] = 0x50; // 0x60 -> 0x50 -> 0x60 loop (after PM cap)
        p.b[0x60] = 0x09;
        assert_eq!(find_msi(&mut p), Err(MsiError::BadCapabilityList));
        let mut p = MockPci::with_msi(true, false);
        p.b[0x34] = 0x10; // inside the standard header
        assert_eq!(find_msi(&mut p), Err(MsiError::BadCapabilityList));
        let mut p = MockPci::with_msi(true, false);
        p.b[CFG_STATUS as usize] = 0;
        assert_eq!(find_msi(&mut p), Err(MsiError::NoCapabilityList));
        let mut p = MockPci::with_msi(true, false);
        p.b[0x60] = 0x10; // not MSI
        p.b[0x61] = 0;
        assert_eq!(find_msi(&mut p), Err(MsiError::NoMsi));
    }

    #[test]
    fn msix_only_device_is_reported_not_claimed() {
        let mut p = MockPci::with_msi(true, false);
        p.b[0x60] = CAP_MSIX;
        p.b[0x61] = 0;
        assert_eq!(find_msi(&mut p), Err(MsiError::MsixOnly));
        assert!(p.log.is_empty(), "no writes while probing");
    }

    #[test]
    fn enable_orders_message_before_enable_bit() {
        let mut p = MockPci::with_msi(true, false);
        let c = find_msi(&mut p).unwrap();
        let m = build_message(0x41, 2, |_| true).unwrap();
        enable(&mut p, &c, m).unwrap();
        assert_eq!(p.read32(0x64), 0xFEE0_2000);
        assert_eq!(p.read32(0x68), 0);
        assert_eq!(p.read16(0x6C), 0x41);
        let ctl = p.read16(0x62);
        assert_eq!(ctl & 1, 1);
        assert_eq!((ctl >> 4) & 7, 0, "single vector");
        assert_ne!(p.read16(CFG_COMMAND) & CMD_INTX_DISABLE, 0);
        // The enable write must be the last control write, after address and data writes.
        let enable_pos = p.log.iter().rposition(|&(o, v)| o == 0x62 && v & 1 == 1).unwrap();
        let addr_pos = p.log.iter().position(|&(o, _)| o == 0x64).unwrap();
        let data_pos = p.log.iter().position(|&(o, _)| o == 0x6C).unwrap();
        assert!(addr_pos < enable_pos && data_pos < enable_pos);
        assert_eq!(enable(&mut p, &c, m), Err(MsiError::AlreadyEnabled));
    }

    #[test]
    fn readback_failure_leaves_msi_disabled() {
        let mut p = MockPci::with_msi(false, false);
        let c = find_msi(&mut p).unwrap();
        p.ro_addr = true;
        let m = build_message(0x41, 2, |_| true).unwrap();
        assert_eq!(enable(&mut p, &c, m), Err(MsiError::ReadbackMismatch));
        assert!(!is_enabled(&mut p, &c));
        assert_eq!(p.read16(CFG_COMMAND) & CMD_INTX_DISABLE, 0, "INTx untouched");
    }

    #[test]
    fn disable_clears_enable_first_and_restores_intx() {
        let mut p = MockPci::with_msi(true, true);
        let c = find_msi(&mut p).unwrap();
        assert_eq!(disable(&mut p, &c), Err(MsiError::NotEnabled));
        enable(&mut p, &c, build_message(0x41, 0, |_| true).unwrap()).unwrap();
        disable(&mut p, &c).unwrap();
        assert!(!is_enabled(&mut p, &c));
        assert_eq!(p.read16(CFG_COMMAND) & CMD_INTX_DISABLE, 0);
    }

    #[test]
    fn address_above_4g_needs_64bit_capability() {
        let mut p = MockPci::with_msi(false, false);
        let c = find_msi(&mut p).unwrap();
        let m = MsiMessage { address: 0x1_FEE0_0000, data: 0x41 };
        assert_eq!(enable(&mut p, &c, m), Err(MsiError::BadDestination));
    }
}

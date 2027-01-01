//! Intel 82540-compatible e1000 descriptor and ring contracts for Nebula.
//!
//! This module contains bounded, allocation-free descriptor primitives. It deliberately
//! does not touch PCI configuration space, MMIO, interrupts, or DMA memory; those operations
//! must be supplied by the admitted device/resource backends before a controller is started.

pub const PCI_VENDOR_INTEL: u16 = 0x8086;
pub const PCI_DEVICE_82540EM: u16 = 0x100e;

pub const REG_CTRL: u32 = 0x0000;
pub const REG_STATUS: u32 = 0x0008;
pub const REG_ICR: u32 = 0x00c0;
pub const REG_IMS: u32 = 0x00d0;
pub const REG_IMC: u32 = 0x00d8;
pub const REG_RCTL: u32 = 0x0100;
pub const REG_TCTL: u32 = 0x0400;
pub const REG_TIPG: u32 = 0x0410;
pub const REG_RDBAL: u32 = 0x2800;
pub const REG_RDBAH: u32 = 0x2804;
pub const REG_RDLEN: u32 = 0x2808;
pub const REG_RDH: u32 = 0x2810;
pub const REG_RDT: u32 = 0x2818;
pub const REG_TDBAL: u32 = 0x3800;
pub const REG_TDBAH: u32 = 0x3804;
pub const REG_TDLEN: u32 = 0x3808;
pub const REG_TDH: u32 = 0x3810;
pub const REG_TDT: u32 = 0x3818;
pub const REG_RAL0: u32 = 0x5400;
pub const REG_RAH0: u32 = 0x5404;

pub const DESCRIPTOR_BYTES: u64 = 16;
pub const RING_ALIGNMENT: u64 = 128;
pub const MIN_RING_DESCRIPTORS: u16 = 8;
pub const MAX_RING_DESCRIPTORS: u16 = 256;
pub const MAX_RX_BUFFER_BYTES: u16 = 2048;
pub const MAX_ETHERNET_FRAME_BYTES: u16 = 1522;

pub const RX_STATUS_DONE: u8 = 1 << 0;
pub const RX_STATUS_END_OF_PACKET: u8 = 1 << 1;
pub const RX_ERROR_MASK: u8 = 0x7f;

pub const TX_STATUS_DONE: u8 = 1 << 0;
pub const TX_CMD_END_OF_PACKET: u8 = 1 << 0;
pub const TX_CMD_INSERT_FCS: u8 = 1 << 1;
pub const TX_CMD_REPORT_STATUS: u8 = 1 << 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum E1000Error {
    InvalidRingCount,
    MisalignedRing,
    AddressOverflow,
    IndexOutOfRange,
    InvalidFrameLength,
    InvalidDmaAddress,
    DescriptorNotComplete,
    FragmentedFrame,
    ReceiveError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DescriptorRing {
    base: u64,
    count: u16,
    bytes: u64,
}

impl DescriptorRing {
    /// Validate a ring before its base/length are programmed into device registers.
    /// The caller must separately prove that the range is a live, device-visible DMA lease.
    pub fn new(base: u64, count: u16) -> Result<Self, E1000Error> {
        if !(MIN_RING_DESCRIPTORS..=MAX_RING_DESCRIPTORS).contains(&count)
            || !count.is_power_of_two()
        {
            return Err(E1000Error::InvalidRingCount);
        }
        if base & (RING_ALIGNMENT - 1) != 0 {
            return Err(E1000Error::MisalignedRing);
        }
        let bytes = u64::from(count) * DESCRIPTOR_BYTES;
        base.checked_add(bytes).ok_or(E1000Error::AddressOverflow)?;
        Ok(Self { base, count, bytes })
    }

    pub const fn base(self) -> u64 {
        self.base
    }
    pub const fn count(self) -> u16 {
        self.count
    }
    pub const fn bytes(self) -> u64 {
        self.bytes
    }

    pub fn descriptor_address(self, index: u16) -> Result<u64, E1000Error> {
        if index >= self.count {
            return Err(E1000Error::IndexOutOfRange);
        }
        Ok(self.base + u64::from(index) * DESCRIPTOR_BYTES)
    }

    pub fn next_index(self, index: u16) -> Result<u16, E1000Error> {
        if index >= self.count {
            return Err(E1000Error::IndexOutOfRange);
        }
        Ok((index + 1) & (self.count - 1))
    }
}

/// Legacy receive descriptor, exactly 16 bytes as consumed by the 82540EM.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RxDescriptor {
    pub buffer_address: u64,
    pub length: u16,
    pub checksum: u16,
    pub status: u8,
    pub errors: u8,
    pub special: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReceivedFrame {
    pub length: u16,
    pub checksum: u16,
    pub vlan_tag: u16,
}

impl RxDescriptor {
    /// Expose a completed, whole Ethernet frame only. Incomplete, split, errored,
    /// zero-length and oversized completions are rejected before a parser sees them.
    pub fn completion(self) -> Result<ReceivedFrame, E1000Error> {
        if self.status & RX_STATUS_DONE == 0 {
            return Err(E1000Error::DescriptorNotComplete);
        }
        if self.status & RX_STATUS_END_OF_PACKET == 0 {
            return Err(E1000Error::FragmentedFrame);
        }
        if self.errors & RX_ERROR_MASK != 0 {
            return Err(E1000Error::ReceiveError);
        }
        if self.length == 0
            || self.length > MAX_RX_BUFFER_BYTES
            || self.length > MAX_ETHERNET_FRAME_BYTES
        {
            return Err(E1000Error::InvalidFrameLength);
        }
        Ok(ReceivedFrame {
            length: u16::from_le(self.length),
            checksum: u16::from_le(self.checksum),
            vlan_tag: u16::from_le(self.special),
        })
    }
}

/// Legacy transmit descriptor, exactly 16 bytes as consumed by the 82540EM.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TxDescriptor {
    pub buffer_address: u64,
    pub length: u16,
    pub checksum_offset: u8,
    pub command: u8,
    pub status: u8,
    pub checksum_start: u8,
    pub special: u16,
}

impl TxDescriptor {
    /// Build a single-buffer Ethernet transmit descriptor. The address must already
    /// refer to a live DMA allocation; this constructor does not establish DMA safety.
    pub fn for_frame(buffer_address: u64, length: u16) -> Result<Self, E1000Error> {
        if buffer_address == 0 {
            return Err(E1000Error::InvalidDmaAddress);
        }
        if length < 14 || length > MAX_ETHERNET_FRAME_BYTES {
            return Err(E1000Error::InvalidFrameLength);
        }
        Ok(Self {
            buffer_address: buffer_address.to_le(),
            length: length.to_le(),
            checksum_offset: 0,
            command: TX_CMD_END_OF_PACKET | TX_CMD_INSERT_FCS | TX_CMD_REPORT_STATUS,
            status: 0,
            checksum_start: 0,
            special: 0,
        })
    }

    pub const fn is_complete(self) -> bool {
        self.status & TX_STATUS_DONE != 0
    }
}

const _: [(); 16] = [(); core::mem::size_of::<RxDescriptor>()];
const _: [(); 16] = [(); core::mem::size_of::<TxDescriptor>()];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_ring_alignment_size_and_bounds() {
        let ring = DescriptorRing::new(0x2000, 16).unwrap();
        assert_eq!(ring.bytes(), 256);
        assert_eq!(ring.descriptor_address(15), Ok(0x20f0));
        assert_eq!(
            ring.descriptor_address(16),
            Err(E1000Error::IndexOutOfRange)
        );
        assert_eq!(ring.next_index(15), Ok(0));
        assert_eq!(ring.next_index(16), Err(E1000Error::IndexOutOfRange));
        assert_eq!(
            DescriptorRing::new(0x2001, 16),
            Err(E1000Error::MisalignedRing)
        );
        assert_eq!(
            DescriptorRing::new(0x2000, 7),
            Err(E1000Error::InvalidRingCount)
        );
        assert_eq!(
            DescriptorRing::new(0x2000, 12),
            Err(E1000Error::InvalidRingCount)
        );
        assert_eq!(
            DescriptorRing::new(u64::MAX - 127, 8),
            Err(E1000Error::AddressOverflow)
        );
    }

    #[test]
    fn accepts_only_complete_bounded_receive_frames() {
        let mut descriptor = RxDescriptor {
            buffer_address: 0x4000,
            length: 128u16.to_le(),
            checksum: 0x1234u16.to_le(),
            status: RX_STATUS_DONE | RX_STATUS_END_OF_PACKET,
            errors: 0,
            special: 7u16.to_le(),
        };
        assert_eq!(
            descriptor.completion(),
            Ok(ReceivedFrame {
                length: 128,
                checksum: 0x1234,
                vlan_tag: 7
            })
        );
        descriptor.status = 0;
        assert_eq!(
            descriptor.completion(),
            Err(E1000Error::DescriptorNotComplete)
        );
        descriptor.status = RX_STATUS_DONE;
        assert_eq!(descriptor.completion(), Err(E1000Error::FragmentedFrame));
        descriptor.status |= RX_STATUS_END_OF_PACKET;
        descriptor.errors = 1;
        assert_eq!(descriptor.completion(), Err(E1000Error::ReceiveError));
        descriptor.errors = 0;
        descriptor.length = (MAX_ETHERNET_FRAME_BYTES + 1).to_le();
        assert_eq!(descriptor.completion(), Err(E1000Error::InvalidFrameLength));
    }

    #[test]
    fn builds_bounded_single_frame_transmit_descriptors() {
        let descriptor = TxDescriptor::for_frame(0x8000, 60).unwrap();
        assert_eq!(u64::from_le(descriptor.buffer_address), 0x8000);
        assert_eq!(u16::from_le(descriptor.length), 60);
        assert_eq!(
            descriptor.command,
            TX_CMD_END_OF_PACKET | TX_CMD_INSERT_FCS | TX_CMD_REPORT_STATUS
        );
        assert!(!descriptor.is_complete());
        assert!(
            TxDescriptor {
                status: TX_STATUS_DONE,
                ..descriptor
            }
            .is_complete()
        );
        assert_eq!(
            TxDescriptor::for_frame(0, 60),
            Err(E1000Error::InvalidDmaAddress)
        );
        assert_eq!(
            TxDescriptor::for_frame(0x8000, 1523),
            Err(E1000Error::InvalidFrameLength)
        );
    }
}

/// Minimum BAR aperture required by the 82540EM register set exposed above.
pub const MIN_REGISTER_APERTURE: usize = (REG_RAH0 as usize) + core::mem::size_of::<u32>();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterAccessError {
    NullBase,
    MisalignedBase,
    ApertureTooSmall,
    UnalignedOffset,
    OffsetOutOfRange,
}

/// A bounded, volatile 32-bit register window over an already-mapped e1000 BAR.
///
/// # Safety
/// The caller must provide a live, exclusively owned, uncached MMIO mapping of the
/// device BAR for at least `length` bytes. The mapping must remain valid for the
/// lifetime of this value, and no other code may concurrently mutate the same
/// registers without the driver's synchronization protocol.
pub struct E1000RegisterWindow {
    base: core::ptr::NonNull<u8>,
    length: usize,
}

impl E1000RegisterWindow {
    /// Construct a register window from a previously admitted and mapped BAR.
    ///
    /// # Safety
    /// `base..base+length` must satisfy the mapping and ownership requirements
    /// documented on `E1000RegisterWindow`.
    pub unsafe fn from_mapped_bar(
        base: *mut u8,
        length: usize,
    ) -> Result<Self, RegisterAccessError> {
        let base = core::ptr::NonNull::new(base).ok_or(RegisterAccessError::NullBase)?;
        if (base.as_ptr() as usize) & (core::mem::align_of::<u32>() - 1) != 0 {
            return Err(RegisterAccessError::MisalignedBase);
        }
        if length < MIN_REGISTER_APERTURE {
            return Err(RegisterAccessError::ApertureTooSmall);
        }
        Ok(Self { base, length })
    }

    fn checked_register(&self, offset: u32) -> Result<*mut u32, RegisterAccessError> {
        let offset = offset as usize;
        if offset & (core::mem::align_of::<u32>() - 1) != 0 {
            return Err(RegisterAccessError::UnalignedOffset);
        }
        let end = offset
            .checked_add(core::mem::size_of::<u32>())
            .ok_or(RegisterAccessError::OffsetOutOfRange)?;
        if end > self.length {
            return Err(RegisterAccessError::OffsetOutOfRange);
        }
        // The constructor's safety contract guarantees that this offset lies inside
        // the live mapped aperture. No physical address is dereferenced directly.
        Ok(unsafe { self.base.as_ptr().add(offset).cast::<u32>() })
    }

    pub fn read32(&self, offset: u32) -> Result<u32, RegisterAccessError> {
        let register = self.checked_register(offset)?;
        core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
        // SAFETY: checked_register proves alignment and bounds; the constructor
        // requires a live MMIO mapping for the lifetime of this window.
        let value = unsafe { core::ptr::read_volatile(register) };
        core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
        Ok(u32::from_le(value))
    }

    pub fn write32(&self, offset: u32, value: u32) -> Result<(), RegisterAccessError> {
        let register = self.checked_register(offset)?;
        core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
        // SAFETY: checked_register proves alignment and bounds; the constructor
        // requires a live MMIO mapping for the lifetime of this window.
        unsafe { core::ptr::write_volatile(register, value.to_le()) };
        core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    pub const fn aperture_length(&self) -> usize {
        self.length
    }
}

#[cfg(test)]
mod register_window_tests {
    use super::*;

    #[test]
    fn register_window_checks_aperture_alignment_and_bounds() {
        let mut registers = [0u32; MIN_REGISTER_APERTURE / 4];
        // SAFETY: the array is aligned, live for the window's scope, and large enough.
        let window = unsafe {
            E1000RegisterWindow::from_mapped_bar(
                registers.as_mut_ptr().cast::<u8>(),
                core::mem::size_of_val(&registers),
            )
        }
        .unwrap();
        assert_eq!(window.aperture_length(), MIN_REGISTER_APERTURE);
        assert_eq!(window.read32(REG_STATUS), Ok(0));
        assert_eq!(window.write32(REG_CTRL, 0x1234_5678), Ok(()));
        assert_eq!(registers[REG_CTRL as usize / 4], 0x1234_5678);
        assert_eq!(
            window.read32(MIN_REGISTER_APERTURE as u32),
            Err(RegisterAccessError::OffsetOutOfRange)
        );
        assert_eq!(
            window.read32(REG_CTRL + 1),
            Err(RegisterAccessError::UnalignedOffset)
        );
    }

    #[test]
    fn register_window_rejects_null_misaligned_and_short_apertures() {
        // SAFETY: null is rejected before it can be dereferenced.
        assert!(matches!(
            unsafe {
                E1000RegisterWindow::from_mapped_bar(core::ptr::null_mut(), MIN_REGISTER_APERTURE)
            },
            Err(RegisterAccessError::NullBase)
        ));
        let mut bytes = [0u8; MIN_REGISTER_APERTURE + 8];
        // SAFETY: the deliberately offset pointer is rejected before access.
        assert!(matches!(
            unsafe {
                E1000RegisterWindow::from_mapped_bar(
                    bytes.as_mut_ptr().wrapping_add(1),
                    MIN_REGISTER_APERTURE,
                )
            },
            Err(RegisterAccessError::MisalignedBase)
        ));
        // SAFETY: the aligned array is not accessed because its aperture is too short.
        assert!(matches!(
            unsafe {
                E1000RegisterWindow::from_mapped_bar(
                    bytes.as_mut_ptr(),
                    MIN_REGISTER_APERTURE - 1,
                )
            },
            Err(RegisterAccessError::ApertureTooSmall)
        ));
    }
}

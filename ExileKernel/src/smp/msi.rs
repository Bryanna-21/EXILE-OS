//! PCI MSI message construction and ordered capability programming.

pub const MSI_ADDRESS_BASE: u32 = 0xFEE0_0000;
pub const MSI_VECTOR_MIN: u8 = 0x30;
pub const MSI_VECTOR_MAX: u8 = 0xEF;
pub const MSI_CONTROL_ENABLE: u16 = 1;
pub const MSI_CONTROL_64BIT: u16 = 1 << 7;
pub const MSI_CONTROL_MME_MASK: u16 = 0b111 << 4;
pub const MSIX_CONTROL_TABLE_SIZE_MASK: u16 = 0x07FF;
pub const MSIX_CONTROL_FUNCTION_MASK: u16 = 1 << 14;
pub const MSIX_CONTROL_ENABLE: u16 = 1 << 15;
pub const MSIX_VECTOR_MASKED: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MsiError {
    InvalidVector,
    DestinationOutOfRange,
    UnsupportedAddressWidth,
    InvalidMessage,
    Device,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MsiMessage {
    pub address_low: u32,
    pub address_high: u32,
    pub data: u16,
}
impl MsiMessage {
    pub fn fixed_delivery(destination_apic_id: u32, vector: u8) -> Result<Self, MsiError> {
        if !(MSI_VECTOR_MIN..=MSI_VECTOR_MAX).contains(&vector) {
            return Err(MsiError::InvalidVector);
        }
        if destination_apic_id > 0xFF {
            return Err(MsiError::DestinationOutOfRange);
        }
        let address_low = MSI_ADDRESS_BASE | (destination_apic_id << 12);
        Ok(Self {
            address_low,
            address_high: 0,
            data: vector as u16,
        })
    }
}

fn validate_message(message: MsiMessage) -> Result<(), MsiError> {
    let vector = message.data as u8;
    if message.data > u8::MAX as u16
        || !(MSI_VECTOR_MIN..=MSI_VECTOR_MAX).contains(&vector)
        || message.address_low & 0xFFF0_0FFF != MSI_ADDRESS_BASE
    {
        return Err(MsiError::InvalidMessage);
    }
    Ok(())
}

pub trait PciMsiConfig {
    fn read_control(&mut self) -> Result<u16, ()>;
    fn write_control(&mut self, value: u16) -> Result<(), ()>;
    fn write_address_low(&mut self, value: u32) -> Result<(), ()>;
    fn write_address_high(&mut self, value: u32) -> Result<(), ()>;
    fn write_data(&mut self, value: u16) -> Result<(), ()>;
}

/// Access to a PCI MSI-X capability's Message Control register. Table BAR mapping and
/// bounds checking remain the responsibility of the platform PCI layer.
pub trait PciMsixConfig {
    fn read_control(&mut self) -> Result<u16, ()>;
    fn write_control(&mut self, value: u16) -> Result<(), ()>;
}

/// Access to one already-mapped MSI-X table. Implementations must use volatile MMIO writes.
pub trait MsixTable {
    fn mask_vector(&mut self, entry: u16, masked: bool) -> Result<(), ()>;
    fn write_message(&mut self, entry: u16, message: MsiMessage) -> Result<(), ()>;
}

/// Configures one MSI-X table entry. The function is masked and MSI-X disabled while the
/// message is changed; the entry is unmasked before MSI-X is enabled and globally unmasked.
pub fn configure_msix(
    device: &mut impl PciMsixConfig,
    table: &mut impl MsixTable,
    entry: u16,
    message: MsiMessage,
) -> Result<(), MsiError> {
    validate_message(message)?;
    let old = device.read_control().map_err(|_| MsiError::Device)?;
    let table_entries = (old & MSIX_CONTROL_TABLE_SIZE_MASK) + 1;
    if entry >= table_entries {
        return Err(MsiError::InvalidMessage);
    }

    // Function Mask protects every vector while the selected table entry is updated.
    let masked_control = (old | MSIX_CONTROL_FUNCTION_MASK) & !MSIX_CONTROL_ENABLE;
    device.write_control(masked_control).map_err(|_| MsiError::Device)?;

    table.mask_vector(entry, true).map_err(|_| MsiError::Device)?;
    table.write_message(entry, message).map_err(|_| MsiError::Device)?;
    table.mask_vector(entry, false).map_err(|_| MsiError::Device)?;

    let enabled_control = (old | MSIX_CONTROL_ENABLE) & !MSIX_CONTROL_FUNCTION_MASK;
    device.write_control(enabled_control).map_err(|_| MsiError::Device)?;
    Ok(())
}

/// Programs MSI with the enable bit written last, after address and data are valid.
pub fn configure_msi(
    device: &mut impl PciMsiConfig,
    message: MsiMessage,
    is_64bit: bool,
) -> Result<(), MsiError> {
    let old = device.read_control().map_err(|_| MsiError::Device)?;

    if is_64bit && old & MSI_CONTROL_64BIT == 0 {
        return Err(MsiError::UnsupportedAddressWidth);
    }

    validate_message(message)?;
    if !is_64bit && message.address_high != 0 {
        return Err(MsiError::InvalidMessage);
    }

    device
        .write_control(old & !MSI_CONTROL_ENABLE)
        .map_err(|_| MsiError::Device)?;
    device
        .write_address_low(message.address_low)
        .map_err(|_| MsiError::Device)?;
    if is_64bit {
        device
            .write_address_high(message.address_high)
            .map_err(|_| MsiError::Device)?;
    }
    device
        .write_data(message.data)
        .map_err(|_| MsiError::Device)?;
    // This implementation configures exactly one message vector.
    // The 64-bit-capable bit is read-only hardware capability information.
    // Preserve it; only clear MME and set MSI Enable after programming.
    let control = old & !(MSI_CONTROL_ENABLE | MSI_CONTROL_MME_MASK);
    device
        .write_control(control | MSI_CONTROL_ENABLE)
        .map_err(|_| MsiError::Device)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Fake {
        control: u16,
        low: u32,
        high: u32,
        data: u16,
        writes: u8,
    }
    impl PciMsiConfig for Fake {
        fn read_control(&mut self) -> Result<u16, ()> {
            Ok(self.control)
        }
        fn write_control(&mut self, v: u16) -> Result<(), ()> {
            self.control = v;
            self.writes += 1;
            Ok(())
        }
        fn write_address_low(&mut self, v: u32) -> Result<(), ()> {
            self.low = v;
            self.writes += 1;
            Ok(())
        }
        fn write_address_high(&mut self, v: u32) -> Result<(), ()> {
            self.high = v;
            self.writes += 1;
            Ok(())
        }
        fn write_data(&mut self, v: u16) -> Result<(), ()> {
            self.data = v;
            self.writes += 1;
            Ok(())
        }
    }
    #[test]
    fn builds_and_programs_64_bit_message() {
        let message = MsiMessage::fixed_delivery(2, 0x40).unwrap();
        let mut fake = Fake {
            control: MSI_CONTROL_64BIT | MSI_CONTROL_MME_MASK,
            ..Fake::default()
        };
        configure_msi(&mut fake, message, true).unwrap();
        assert_eq!(fake.low, MSI_ADDRESS_BASE | (2 << 12));
        assert_eq!(fake.data, 0x40);
        assert_ne!(fake.control & MSI_CONTROL_ENABLE, 0);
        assert_ne!(fake.control & MSI_CONTROL_64BIT, 0);
        assert_eq!(fake.control & MSI_CONTROL_MME_MASK, 0);
        assert_eq!(fake.writes, 5);
    }
    #[test]
    fn preserves_64_bit_capability_when_programming_32_bit_message() {
        let message = MsiMessage::fixed_delivery(1, 0x41).unwrap();
        let mut fake = Fake {
            control: MSI_CONTROL_64BIT,
            ..Fake::default()
        };

        configure_msi(&mut fake, message, false).unwrap();

        assert_ne!(fake.control & MSI_CONTROL_64BIT, 0);
        assert_ne!(fake.control & MSI_CONTROL_ENABLE, 0);
        assert_eq!(fake.high, 0);
    }

    #[test]
    fn rejects_unsupported_64_bit_capability_before_writing() {
        let message = MsiMessage::fixed_delivery(1, 0x40).unwrap();
        let mut fake = Fake::default();
        assert_eq!(
            configure_msi(&mut fake, message, true),
            Err(MsiError::UnsupportedAddressWidth)
        );
        assert_eq!(fake.writes, 0);
    }

    #[test]
    fn rejects_reserved_smp_vectors() {
        assert_eq!(
            MsiMessage::fixed_delivery(1, 0xF0),
            Err(MsiError::InvalidVector)
        );
    }


    #[derive(Default)]
    struct FakeMsixDevice {
        control: u16,
        writes: Vec<u16>,
    }
    impl PciMsixConfig for FakeMsixDevice {
        fn read_control(&mut self) -> Result<u16, ()> { Ok(self.control) }
        fn write_control(&mut self, value: u16) -> Result<(), ()> {
            self.writes.push(value);
            self.control = value;
            Ok(())
        }
    }
    #[derive(Default)]
    struct FakeMsixTable {
        masked: Vec<(u16, bool)>,
        messages: Vec<(u16, MsiMessage)>,
    }
    impl MsixTable for FakeMsixTable {
        fn mask_vector(&mut self, entry: u16, masked: bool) -> Result<(), ()> {
            self.masked.push((entry, masked));
            Ok(())
        }
        fn write_message(&mut self, entry: u16, message: MsiMessage) -> Result<(), ()> {
            self.messages.push((entry, message));
            Ok(())
        }
    }

    #[test]
    fn configures_msix_entry_while_function_is_masked() {
        let mut device = FakeMsixDevice { control: 3, ..Default::default() };
        let mut table = FakeMsixTable::default();
        let message = MsiMessage::fixed_delivery(2, 0x40).unwrap();
        configure_msix(&mut device, &mut table, 2, message).unwrap();
        assert_eq!(device.writes.len(), 2);
        assert_ne!(device.writes[0] & MSIX_CONTROL_FUNCTION_MASK, 0);
        assert_eq!(device.writes[0] & MSIX_CONTROL_ENABLE, 0);
        assert_ne!(device.writes[1] & MSIX_CONTROL_ENABLE, 0);
        assert_eq!(device.writes[1] & MSIX_CONTROL_FUNCTION_MASK, 0);
        assert_eq!(table.masked, [(2, true), (2, false)]);
        assert_eq!(table.messages, [(2, message)]);
    }

    #[test]
    fn rejects_msix_table_entry_out_of_range() {
        let mut device = FakeMsixDevice { control: 0, ..Default::default() };
        let mut table = FakeMsixTable::default();
        let message = MsiMessage::fixed_delivery(1, 0x41).unwrap();
        assert_eq!(configure_msix(&mut device, &mut table, 1, message), Err(MsiError::InvalidMessage));
        assert!(device.writes.is_empty());
        assert!(table.messages.is_empty());
    }

}

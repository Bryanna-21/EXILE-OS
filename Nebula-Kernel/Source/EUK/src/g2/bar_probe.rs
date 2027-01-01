//! Explicitly gated BAR sizing protocol contract.
//!
//! G2 supplies pure mask decoding plus a reversible protocol. There is deliberately
//! no automatic hardware implementation: a driver-specific caller must obtain exclusive
//! ownership and a quiescence guard before providing a `BarProbeBackend`.
use super::bar::{decode_sized_bar, BarError, BarResource};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarProbeData {
    pub low: u32,
    pub high: Option<u32>,
    pub mask_low: u32,
    pub mask_high: Option<u32>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeError {
    NotQuiesced,
    UnsupportedHeader,
    Backend,
    RestoreFailed,
    Decode(BarError),
}

/// Marker proving that the caller has exclusive access and the device is quiesced.
/// Its constructor is intentionally unsafe and requires driver-level knowledge.
pub struct DeviceQuiescence {
    _private: (),
}
impl DeviceQuiescence {
    /// # Safety
    /// Caller must have disabled device activity, acquired exclusive config-space access,
    /// and ensured no concurrent CPU or firmware agent can access this function.
    pub unsafe fn new_exclusive_quiescence() -> Self {
        Self { _private: () }
    }
}

/// `SavedState` must preserve the command register and every BAR touched; `restore` must
/// restore BAR values first and the original command register last, even after a failed write.
pub trait BarProbeBackend {
    type SavedState: Copy;
    fn save_and_disable_decode(&mut self) -> Result<Self::SavedState, ProbeError>;
    fn read_bar(&mut self, index: u8) -> Result<u32, ProbeError>;
    fn write_bar(&mut self, index: u8, value: u32) -> Result<(), ProbeError>;
    fn restore(&mut self, saved: Self::SavedState) -> Result<(), ProbeError>;
}

/// Probe one BAR with mandatory restoration. Callers must not expose this to discovery code.
pub fn probe_bar<B: BarProbeBackend>(
    _guard: &DeviceQuiescence, backend: &mut B, index: u8, is_64_bit: bool,
) -> Result<Option<BarResource>, ProbeError> {
    if index >= 6 || (is_64_bit && index == 5) {
        return Err(ProbeError::UnsupportedHeader);
    }
    let saved = backend.save_and_disable_decode()?;
    let operation = (|| {
        let low = backend.read_bar(index)?;
        if low == 0 {
            return Ok(None);
        }
        let actual_64 = low & 1 == 0 && ((low >> 1) & 3) == 2;
        if actual_64 != is_64_bit {
            return Err(ProbeError::UnsupportedHeader);
        }
        let high = if is_64_bit {
            Some(backend.read_bar(index + 1)?)
        } else {
            None
        };
        backend.write_bar(index, u32::MAX)?;
        if is_64_bit {
            backend.write_bar(index + 1, u32::MAX)?;
        }
        let mask_low = backend.read_bar(index)?;
        let mask_high = if is_64_bit {
            Some(backend.read_bar(index + 1)?)
        } else {
            None
        };
        // Restore BAR values before decoding, while decode remains disabled.
        backend.write_bar(index, low)?;
        if let Some(hi) = high {
            backend.write_bar(index + 1, hi)?;
        }
        decode_sized_bar(index, low, high, mask_low, mask_high).map_err(ProbeError::Decode)
    })();
    let restored = backend.restore(saved);
    match (operation, restored) {
        (Ok(value), Ok(())) => Ok(value),
        (_, Err(_)) => Err(ProbeError::RestoreFailed),
        (Err(error), Ok(())) => Err(error),
    }
}

/// Saved PCI function state for a reversible mechanism-#1 BAR probe. All six BAR
/// dwords are captured because a probe may fail after changing either half of a
/// 64-bit BAR. Decode is disabled before any BAR write and the original command
/// register is restored last.
#[derive(Debug, Clone, Copy)]
pub struct Mechanism1BarState {
    command: u16,
    bars: [u32; 6],
}

/// Hardware-facing BAR probe adapter over Nebula's checked PCI configuration
/// mechanism. The caller must still provide the unsafe quiescence proof required
/// by `probe_bar`; this adapter does not make a live device safe to probe.
pub struct Mechanism1BarProbe<'a, P: crate::pci::ConfigPortAccess> {
    config: &'a mut crate::pci::ConfigMechanism1<P>,
    bus: u8,
    device: u8,
    function: u8,
}

impl<'a, P: crate::pci::ConfigPortAccess> Mechanism1BarProbe<'a, P> {
    pub fn new(
        config: &'a mut crate::pci::ConfigMechanism1<P>,
        bus: u8,
        device: u8,
        function: u8,
    ) -> Self {
        Self {
            config,
            bus,
            device,
            function,
        }
    }

    fn bar_offset(index: u8) -> Result<u16, ProbeError> {
        if index >= 6 {
            return Err(ProbeError::UnsupportedHeader);
        }
        Ok(0x10 + u16::from(index) * 4)
    }
}

impl<P: crate::pci::ConfigPortAccess> BarProbeBackend for Mechanism1BarProbe<'_, P> {
    type SavedState = Mechanism1BarState;

    fn save_and_disable_decode(&mut self) -> Result<Self::SavedState, ProbeError> {
        use crate::pci::{PCI_COMMAND_IO_SPACE, PCI_COMMAND_MEMORY_SPACE};
        let command = self
            .config
            .read_word(self.bus, self.device, self.function, 0x04)
            .map_err(|_| ProbeError::Backend)?;
        let mut bars = [0; 6];
        for (index, value) in bars.iter_mut().enumerate() {
            *value = self
                .config
                .read_dword(
                    self.bus,
                    self.device,
                    self.function,
                    0x10 + index as u16 * 4,
                )
                .map_err(|_| ProbeError::Backend)?;
        }

        let disabled = command & !(PCI_COMMAND_IO_SPACE | PCI_COMMAND_MEMORY_SPACE);
        if disabled != command
            && self
                .config
                .write_word(self.bus, self.device, self.function, 0x04, disabled)
                .is_err()
        {
            // A failed write is not assumed to be side-effect free. Best-effort
            // restoration keeps the command register in its captured state.
            let _ = self
                .config
                .write_word(self.bus, self.device, self.function, 0x04, command);
            return Err(ProbeError::Backend);
        }
        Ok(Mechanism1BarState { command, bars })
    }

    fn read_bar(&mut self, index: u8) -> Result<u32, ProbeError> {
        let offset = Self::bar_offset(index)?;
        self.config
            .read_dword(self.bus, self.device, self.function, offset)
            .map_err(|_| ProbeError::Backend)
    }

    fn write_bar(&mut self, index: u8, value: u32) -> Result<(), ProbeError> {
        let offset = Self::bar_offset(index)?;
        self.config
            .write_dword(self.bus, self.device, self.function, offset, value)
            .map_err(|_| ProbeError::Backend)
    }

    fn restore(&mut self, saved: Self::SavedState) -> Result<(), ProbeError> {
        let mut failed = false;
        // Restore high BARs before low BARs, then restore decode only after every
        // resource register has had a restoration attempt.
        for index in (0..6).rev() {
            if self
                .config
                .write_dword(
                    self.bus,
                    self.device,
                    self.function,
                    0x10 + index * 4,
                    saved.bars[index as usize],
                )
                .is_err()
            {
                failed = true;
            }
        }
        if self
            .config
            .write_word(self.bus, self.device, self.function, 0x04, saved.command)
            .is_err()
        {
            failed = true;
        }
        if failed {
            Err(ProbeError::RestoreFailed)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod mechanism1_tests {
    use super::*;
    use crate::pci::{ConfigError, ConfigMechanism1, ConfigPortAccess};

    struct FakeConfig {
        registers: [u32; 64],
    }

    impl Default for FakeConfig {
        fn default() -> Self {
            Self { registers: [0; 64] }
        }
    }

    impl ConfigPortAccess for FakeConfig {
        fn read8(&mut self, _: u8, _: u8, _: u8, offset: u16) -> Result<u8, ConfigError> {
            Ok((self.registers[(offset as usize) / 4] >> ((offset as u32 % 4) * 8)) as u8)
        }

        fn read16(&mut self, _: u8, _: u8, _: u8, offset: u16) -> Result<u16, ConfigError> {
            Ok((self.registers[(offset as usize) / 4] >> ((offset as u32 % 4) * 8)) as u16)
        }

        fn read32(&mut self, _: u8, _: u8, _: u8, offset: u16) -> Result<u32, ConfigError> {
            Ok(self.registers[(offset as usize) / 4])
        }

        fn write8(
            &mut self,
            _: u8,
            _: u8,
            _: u8,
            offset: u16,
            value: u8,
        ) -> Result<(), ConfigError> {
            let index = (offset as usize) / 4;
            let shift = (offset as u32 % 4) * 8;
            self.registers[index] =
                (self.registers[index] & !(0xff << shift)) | (u32::from(value) << shift);
            Ok(())
        }

        fn write16(
            &mut self,
            _: u8,
            _: u8,
            _: u8,
            offset: u16,
            value: u16,
        ) -> Result<(), ConfigError> {
            let index = (offset as usize) / 4;
            let shift = (offset as u32 % 4) * 8;
            self.registers[index] =
                (self.registers[index] & !(0xffff << shift)) | (u32::from(value) << shift);
            Ok(())
        }

        fn write32(
            &mut self,
            _: u8,
            _: u8,
            _: u8,
            offset: u16,
            value: u32,
        ) -> Result<(), ConfigError> {
            self.registers[(offset as usize) / 4] = value;
            Ok(())
        }
    }

    #[test]
    fn mechanism1_probe_saves_disables_and_restores_all_bar_state() {
        use crate::pci::{
            PCI_COMMAND_BUS_MASTER, PCI_COMMAND_IO_SPACE, PCI_COMMAND_MEMORY_SPACE,
        };

        let mut raw = FakeConfig::default();
        raw.registers[1] = 0xa5a5_0407; // command + adjacent status
        raw.registers[4] = 0x8000_0008;
        raw.registers[5] = 0x0000_0004;
        raw.registers[6] = 0x0000_0001;
        raw.registers[7] = 0x0000_2000;
        raw.registers[8] = 0x0000_3000;
        raw.registers[9] = 0x0000_4000;
        let mut config = ConfigMechanism1::new(raw);
        let saved;

        {
            let mut backend = Mechanism1BarProbe::new(&mut config, 0, 3, 0);
            saved = backend.save_and_disable_decode().unwrap();
            assert_eq!(
                backend.config.read_word(0, 3, 0, 4).unwrap()
                    & (PCI_COMMAND_IO_SPACE | PCI_COMMAND_MEMORY_SPACE),
                0
            );
            backend.write_bar(0, u32::MAX).unwrap();
            backend.write_bar(1, u32::MAX).unwrap();
            backend.restore(saved).unwrap();
        }

        let raw = config.into_io();
        assert_eq!(raw.registers[1] as u16, 0x0407);
        assert_eq!(raw.registers[1] >> 16, 0xa5a5);
        assert_eq!(
            &raw.registers[4..10],
            &[
                0x8000_0008,
                0x0000_0004,
                0x0000_0001,
                0x0000_2000,
                0x0000_3000,
                0x0000_4000,
            ]
        );
        assert_ne!((raw.registers[1] as u16) & PCI_COMMAND_BUS_MASTER, 0);
    }

    #[test]
    fn mechanism1_probe_rejects_invalid_bar_index() {
        let mut config = ConfigMechanism1::new(FakeConfig::default());
        let mut backend = Mechanism1BarProbe::new(&mut config, 0, 0, 0);
        assert_eq!(backend.read_bar(6), Err(ProbeError::UnsupportedHeader));
    }
}

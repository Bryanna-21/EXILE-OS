//! Explicitly gated BAR sizing protocol contract.
//!
//! G2 supplies pure mask decoding plus a reversible protocol. There is deliberately
//! no automatic hardware implementation: a driver-specific caller must obtain exclusive
//! ownership and a quiescence guard before providing a `BarProbeBackend`.
use super::bar::{decode_sized_bar, BarError, BarResource};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarProbeData { pub low: u32, pub high: Option<u32>, pub mask_low: u32, pub mask_high: Option<u32> }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeError { NotQuiesced, UnsupportedHeader, Backend, RestoreFailed, Decode(BarError) }

/// Marker proving that the caller has exclusive access and the device is quiesced.
/// Its constructor is intentionally unsafe and requires driver-level knowledge.
pub struct DeviceQuiescence { _private: () }
impl DeviceQuiescence {
    /// # Safety
    /// Caller must have disabled device activity, acquired exclusive config-space access,
    /// and ensured no concurrent CPU or firmware agent can access this function.
    pub unsafe fn new_exclusive_quiescence() -> Self { Self { _private: () } }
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
    if index >= 6 || (is_64_bit && index == 5) { return Err(ProbeError::UnsupportedHeader); }
    let saved = backend.save_and_disable_decode()?;
    let operation = (|| {
        let low = backend.read_bar(index)?;
        if low == 0 { return Ok(None); }
        let actual_64 = low & 1 == 0 && ((low >> 1) & 3) == 2;
        if actual_64 != is_64_bit { return Err(ProbeError::UnsupportedHeader); }
        let high = if is_64_bit { Some(backend.read_bar(index + 1)?) } else { None };
        backend.write_bar(index, u32::MAX)?;
        if is_64_bit { backend.write_bar(index + 1, u32::MAX)?; }
        let mask_low = backend.read_bar(index)?;
        let mask_high = if is_64_bit { Some(backend.read_bar(index + 1)?) } else { None };
        // Restore BAR values before decoding, while decode remains disabled.
        backend.write_bar(index, low)?;
        if let Some(hi) = high { backend.write_bar(index + 1, hi)?; }
        decode_sized_bar(index, low, high, mask_low, mask_high).map_err(ProbeError::Decode)
    })();
    let restored = backend.restore(saved);
    match (operation, restored) {
        (Ok(value), Ok(())) => Ok(value),
        (_, Err(_)) => Err(ProbeError::RestoreFailed),
        (Err(error), Ok(())) => Err(error),
    }
}

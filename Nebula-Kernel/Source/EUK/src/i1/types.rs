//! Typed identifiers and small enums shared across I1.
use core::num::NonZeroU32;

use super::error::{I1Error, Result};
use super::generation::Generation;

/// Maximum BAR slots in a PCI type-0 header.
pub const MAX_BARS: usize = 6;
/// Per-device reservation quota enforced by the registry.
pub const MAX_RESERVATIONS_PER_DEVICE: u16 = 16;

/// Generation-checked identity of one reservation slot occupant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceId {
    pub(crate) slot: u16,
    pub(crate) generation: Generation,
}
impl ResourceId {
    pub const fn slot(self) -> u16 {
        self.slot
    }
    pub const fn generation(self) -> Generation {
        self.generation
    }
}

/// Identity of the subsystem holding a reservation (driver binding, probe, test harness).
/// Distinct from the `DeviceId` that owns the hardware resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HolderId(NonZeroU32);
impl HolderId {
    pub fn new(raw: u32) -> Result<Self> {
        NonZeroU32::new(raw).map(Self).ok_or(I1Error::InvalidHolder)
    }
    pub const fn get(self) -> u32 {
        self.0.get()
    }
}

/// Sharing contract. `SameDevice` permits overlap only between reservations that both opt in
/// and belong to the same `DeviceId` (for example sub-windows of one BAR). Distinct devices
/// never share, and `Exclusive` never shares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sharing {
    Exclusive,
    SameDevice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReservationState {
    Active,
    ReleasePending,
}

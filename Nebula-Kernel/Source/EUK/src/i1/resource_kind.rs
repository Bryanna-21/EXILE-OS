//! Supported PCI resource categories.
use crate::g2::resource::AddressSpace;
use crate::pci::BarKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    Mmio32,
    MmioBelow1M,
    Mmio64,
    IoPort,
    /// Expansion ROM window. Descriptor-only: I1 never sizes ROM BARs (needs a config write).
    ExpansionRom,
}

impl ResourceKind {
    pub const fn space(self) -> AddressSpace {
        match self {
            Self::IoPort => AddressSpace::IoPort,
            _ => AddressSpace::Mmio,
        }
    }
    pub const fn from_bar_kind(kind: BarKind) -> Self {
        match kind {
            BarKind::IoPort => Self::IoPort,
            BarKind::Memory32 => Self::Mmio32,
            BarKind::MemoryBelow1M => Self::MmioBelow1M,
            BarKind::Memory64 => Self::Mmio64,
        }
    }
    /// Exclusive upper bound of addresses this kind can legally decode.
    pub const fn max_end(self) -> u64 {
        match self {
            Self::IoPort => 0x1_0000,
            Self::MmioBelow1M => 1 << 20,
            Self::Mmio32 | Self::ExpansionRom => 1 << 32,
            Self::Mmio64 => 1 << 52,
        }
    }
    pub const fn is_memory(self) -> bool {
        !matches!(self, Self::IoPort)
    }
    pub const fn is_bar_backed(self) -> bool {
        !matches!(self, Self::ExpansionRom)
    }
    /// Smallest legal BAR size for this kind.
    pub const fn min_size(self) -> u64 {
        match self {
            Self::IoPort => 4,
            _ => 16,
        }
    }
}

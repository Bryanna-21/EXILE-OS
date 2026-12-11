//! Physical controller operations are intentionally unavailable in J4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareOperation {
    ReadController,
    ProgramRoute,
    MaskSource,
    UnmaskSource,
    Acknowledge,
    EnableDelivery,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareStatus {
    Unsupported,
}
pub const fn perform(_: HardwareOperation) -> HardwareStatus {
    HardwareStatus::Unsupported
}

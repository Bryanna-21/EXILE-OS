//! Physical controller operations are intentionally unavailable in J4.
//! No hardware backend is registered or invoked by the default boot path.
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

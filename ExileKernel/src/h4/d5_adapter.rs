//! D5 exclusion is intentional: D5 FrameAlloc/PhysMem addresses do not carry H2 capabilities.
use super::error::H4Error;

pub const D5_INTEGRATION_ENABLED: bool = false;
pub const D5_DEFERRED_REASON: &str =
    "D5 destroy uses FrameAlloc/PhysMem and has no genuine H2FrameHandle transfer contract.";

pub fn require_h2_capability() -> Result<(), H4Error> {
    Err(H4Error::D5Deferred)
}

use super::error::H4Error;
use crate::h2::{FrameOwner, H2OwnershipSnapshot};

pub fn validate(snapshot: &H2OwnershipSnapshot, expected: FrameOwner) -> Result<(), H4Error> {
    if snapshot.owner != expected {
        return Err(H4Error::OwnerMismatch);
    }
    if snapshot.references != 1 {
        return Err(H4Error::Referenced);
    }
    if snapshot.pins != 0 {
        return Err(H4Error::Pinned);
    }
    if snapshot.pages == 0 || snapshot.physical == 0 || snapshot.physical & 4095 != 0 {
        return Err(H4Error::InvalidIdentity);
    }
    Ok(())
}

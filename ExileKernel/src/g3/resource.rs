//! Adapter over G2's generation-checked resource leases.
use super::{Error, Result};
use crate::{
    e2::device_id::DeviceId,
    g2::{
        registry::{ResourceLease, ResourceManager},
        resource::{ResourceOwner, ResourceRange},
    },
};

pub const MAX_DEVICE_RESOURCES: usize = 6;
pub type LeaseSet = [Option<ResourceLease>; MAX_DEVICE_RESOURCES];

pub fn reserve<const N: usize>(
    manager: &mut ResourceManager<N>,
    owner: DeviceId,
    ranges: [Option<ResourceRange>; MAX_DEVICE_RESOURCES],
) -> Result<LeaseSet> {
    manager
        .reserve_batch(ResourceOwner(owner), ranges)
        .map_err(|_| Error::ResourceConflict)
}

/// Releases in reverse acquisition order. A failed lease remains in the set so
/// the caller can retry cleanup without losing ownership information.
pub fn release<const N: usize>(
    manager: &mut ResourceManager<N>,
    leases: &mut LeaseSet,
) -> Result<()> {
    for index in (0..MAX_DEVICE_RESOURCES).rev() {
        if let Some(lease) = leases[index] {
            manager.release(lease).map_err(|_| Error::StaleLease)?;
            leases[index] = None;
        }
    }
    Ok(())
}

//! Explicit reverse-order rollback for acquired G2 resource leases.
use super::{
    resource::{self, LeaseSet},
    Error,
    Result,
};
use crate::g2::registry::ResourceManager;

pub fn rollback<const N: usize>(
    manager: &mut ResourceManager<N>,
    leases: &mut LeaseSet,
) -> Result<()> {
    resource::release(manager, leases).map_err(|error| match error {
        Error::StaleLease => Error::StaleLease,
        _ => Error::ResourceConflict,
    })
}

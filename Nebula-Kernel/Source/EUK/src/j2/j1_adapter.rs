use super::error::Result;
use crate::{
    i1::device::DeviceTable,
    j1::{handle::InterruptHandle, registry::InterruptRegistry, snapshot::InterruptLeaseSnapshot},
};
/// Bind only through I1's actual registered-device table; arbitrary identity providers are not accepted by J2.
pub fn claim<const N: usize, const V: usize, const D: usize>(
    r: &mut InterruptRegistry<N, V>,
    h: &InterruptHandle,
    d: &DeviceTable<D>,
) -> Result<InterruptLeaseSnapshot> {
    Ok(r.claim_handler_binding(h, d)?)
}
pub fn release<const N: usize, const V: usize>(
    r: &mut InterruptRegistry<N, V>,
    h: &InterruptHandle,
) -> Result<()> {
    Ok(r.release_handler_binding(h)?)
}

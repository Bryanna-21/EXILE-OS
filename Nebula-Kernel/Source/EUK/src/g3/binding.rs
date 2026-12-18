//! Transactional metadata binding. No driver callback or hardware activation is invoked.
use super::{
    device::PciDevice,
    driver::DriverDescriptor,
    lifecycle::{Lifecycle, State},
    matching,
    resource::{self, LeaseSet},
    Error,
    Result,
};
use crate::{
    e2::device_id::DeviceId,
    g2::{registry::ResourceManager, resource::ResourceRange},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub device: PciDevice,
    pub driver: DriverDescriptor,
    pub device_id: DeviceId,
    pub leases: LeaseSet,
    pub lifecycle: Lifecycle,
}

pub fn prepare<const N: usize>(
    manager: &mut ResourceManager<N>,
    device: PciDevice,
    driver: DriverDescriptor,
    id: DeviceId,
    ranges: [Option<ResourceRange>; 6],
) -> Result<Binding> {
    if !matching::matches(driver, device.key) {
        return Err(Error::NoMatchingDriver);
    }

    let mut lifecycle = Lifecycle::new();
    lifecycle.advance(State::CapabilitiesRead)?;
    lifecycle.advance(State::Matched)?;
    let leases = resource::reserve(manager, id, ranges)?;
    lifecycle.advance(State::ResourcesReserved)?;
    lifecycle.advance(State::Bound)?;

    Ok(Binding { device, driver, device_id: id, leases, lifecycle })
}

pub fn release<const N: usize>(
    manager: &mut ResourceManager<N>,
    binding: &mut Binding,
) -> Result<()> {
    if !binding.lifecycle.can_release() {
        return Err(Error::InvalidState);
    }

    // resource::release clears each slot only after that lease is released. If a
    // later release fails, the remaining leases stay in the binding for retry.
    resource::release(manager, &mut binding.leases)?;
    binding.lifecycle.advance(State::Released)?;
    Ok(())
}

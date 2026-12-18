//! Deterministic PCI ID matching: specificity, then priority, then lower driver ID.
use super::{
    driver::{DeviceKey, DriverDescriptor},
    Error,
    Result,
};

pub fn matches(driver: DriverDescriptor, key: DeviceKey) -> bool {
    let id = driver.match_id;
    (id.vendor == u16::MAX || id.vendor == key.vendor)
        && (id.device == u16::MAX || id.device == key.device)
        && (id.subvendor == u16::MAX || id.subvendor == key.subvendor)
        && (id.subdevice == u16::MAX || id.subdevice == key.subdevice)
        && id.class.is_none_or(|value| value == key.class)
        && id.subclass.is_none_or(|value| value == key.subclass)
        && id.prog_if.is_none_or(|value| value == key.prog_if)
}

pub fn specificity(driver: DriverDescriptor) -> u8 {
    let id = driver.match_id;
    u8::from(id.vendor != u16::MAX)
        + u8::from(id.device != u16::MAX)
        + u8::from(id.subvendor != u16::MAX)
        + u8::from(id.subdevice != u16::MAX)
        + u8::from(id.class.is_some())
        + u8::from(id.subclass.is_some())
        + u8::from(id.prog_if.is_some())
}

pub fn choose<const N: usize>(
    drivers: &[Option<DriverDescriptor>; N],
    key: DeviceKey,
) -> Result<DriverDescriptor> {
    let mut best: Option<DriverDescriptor> = None;

    for driver in drivers.iter().flatten().copied() {
        if !matches(driver, key) {
            continue;
        }

        best = Some(match best {
            None => driver,
            Some(current) => {
                let candidate_rank = (
                    specificity(driver),
                    driver.priority,
                    core::cmp::Reverse(driver.id),
                );
                let current_rank = (
                    specificity(current),
                    current.priority,
                    core::cmp::Reverse(current.id),
                );
                if candidate_rank > current_rank { driver } else { current }
            }
        });
    }

    best.ok_or(Error::NoMatchingDriver)
}

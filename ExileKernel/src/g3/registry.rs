//! Fixed-capacity driver registry; duplicate IDs are rejected.
use super::{driver::DriverDescriptor, Error, Result};

pub struct DriverRegistry<const N: usize> {
    items: [Option<DriverDescriptor>; N],
    len: usize,
}

impl<const N: usize> DriverRegistry<N> {
    pub const fn new() -> Self {
        Self { items: [None; N], len: 0 }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn as_array(&self) -> &[Option<DriverDescriptor>; N] {
        &self.items
    }

    pub fn register(&mut self, driver: DriverDescriptor) -> Result<()> {
        if driver.id == 0 || driver.name.is_empty() {
            return Err(Error::InvalidState);
        }
        if self.items.iter().flatten().any(|item| item.id == driver.id) {
            return Err(Error::DuplicateDriver);
        }
        let slot = self.items.iter().position(Option::is_none).ok_or(Error::RegistryFull)?;
        self.items[slot] = Some(driver);
        self.len += 1;
        Ok(())
    }

    pub fn unregister(&mut self, id: u32) -> Result<DriverDescriptor> {
        let slot = self.items
            .iter()
            .position(|item| item.is_some_and(|driver| driver.id == id))
            .ok_or(Error::NoMatchingDriver)?;
        let driver = self.items[slot].take().ok_or(Error::NoMatchingDriver)?;
        self.len -= 1;
        Ok(driver)
    }
}

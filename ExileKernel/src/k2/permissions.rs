use crate::k2::error::K2Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Permissions {
    pub read: bool,
    pub write: bool,
    pub execute: bool,
    pub user: bool,
}

impl Permissions {
    pub const KERNEL_RX: Self = Self {
        read: true,
        write: false,
        execute: true,
        user: false,
    };

    pub const KERNEL_RW: Self = Self {
        read: true,
        write: true,
        execute: false,
        user: false,
    };

    pub fn validate(self) -> Result<(), K2Error> {
        if self.write && self.execute {
            return Err(K2Error::WritableExecutable);
        }
        if self.execute && !self.read {
            return Err(K2Error::InvalidState);
        }
        Ok(())
    }
}

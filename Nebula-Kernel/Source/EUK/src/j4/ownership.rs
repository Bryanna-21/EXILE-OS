use crate::j4::{
    errors::{J4Error, Result},
    identity::Key,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ownership {
    pub registry_tag: u32,
    pub key: Key,
    pub owner: u32,
}
impl Ownership {
    pub fn validate(&self, tag: u32, key: Key, owner: u32) -> Result<()> {
        if self.registry_tag != tag {
            return Err(J4Error::ForeignHandle);
        }
        if self.key != key {
            return Err(J4Error::StaleHandle);
        }
        if self.owner != owner {
            return Err(J4Error::WrongOwner);
        }
        Ok(())
    }
}

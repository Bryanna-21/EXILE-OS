use super::error::{Error, Result};
use crate::guardian_b::subject::Subject;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndpointRights(u8);
impl EndpointRights {
    pub const NONE: Self = Self(0);
    pub const SEND: Self = Self(1);
    pub const RECEIVE: Self = Self(2);
    pub const fn contains(self, o: Self) -> bool {
        self.0 & o.0 == o.0
    }
    pub const fn union(self, o: Self) -> Self {
        Self(self.0 | o.0)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IpcEndpoint {
    pub id: u32,
    pub owner: Subject,
    pub rights: EndpointRights,
    pub max_message: u32,
    pub generation: u32,
}
impl IpcEndpoint {
    pub const fn new(
        id: u32,
        owner: Subject,
        rights: EndpointRights,
        max: u32,
        g: u32,
    ) -> Result<Self> {
        if id == 0 || max == 0 || g == 0 {
            Err(Error::InvalidIdentity)
        } else {
            Ok(Self {
                id,
                owner,
                rights,
                max_message: max,
                generation: g,
            })
        }
    }
    pub const fn permits_send(self) -> bool {
        self.rights.contains(EndpointRights::SEND)
    }
    pub const fn permits_receive(self) -> bool {
        self.rights.contains(EndpointRights::RECEIVE)
    }
}

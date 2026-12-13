use super::error::{Error, Result};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdminRights(u16);
impl AdminRights {
    pub const NONE: Self = Self(0);
    pub const STATUS: Self = Self(1);
    pub const POLICY: Self = Self(2);
    pub const LOCKDOWN: Self = Self(4);
    pub const RECOVERY: Self = Self(8);
    pub const AUDIT_EXPORT: Self = Self(16);
    pub const fn contains(self, r: Self) -> bool {
        self.0 & r.0 == r.0
    }
    pub const fn union(self, r: Self) -> Self {
        Self(self.0 | r.0)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdminPrincipal {
    pub id: u64,
    pub rights: AdminRights,
    pub generation: u32,
}
impl AdminPrincipal {
    pub fn authorize(self, right: AdminRights, authenticated: bool) -> Result<()> {
        if self.id == 0 || self.generation == 0 || !authenticated || !self.rights.contains(right) {
            Err(Error::Unauthorized)
        } else {
            Ok(())
        }
    }
}

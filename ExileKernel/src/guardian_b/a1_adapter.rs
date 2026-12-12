use super::error::{Error, Result};
use crate::guardian::boot::BootTrustSession;
use crate::guardian_a2::{A1Evidence, Grant, GrantLevel, validate_evidence};
#[derive(Debug, Clone, Copy)]
pub struct BootGrant {
    grant: Grant,
    level: GrantLevel,
}
impl BootGrant {
    pub fn validate(s: &BootTrustSession, restricted: bool) -> Result<Self> {
        let evidence = A1Evidence::from_session(s);
        let grant = validate_evidence(&evidence, restricted).map_err(|_| Error::Trust)?;
        let level = grant.level();
        Ok(Self { grant, level })
    }
    pub const fn level(&self) -> GrantLevel {
        self.level
    }
    pub const fn grant(&self) -> &Grant {
        &self.grant
    }
}

use super::error::{Error, Result};
use crate::guardian_a2::{Monitor, RegionId, RegionTrust};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeTrust {
    pub trusted: bool,
    pub generation: u64,
}
pub fn inspect(m: &Monitor, id: RegionId) -> Result<RuntimeTrust> {
    let r = m.record_of(id).ok_or(Error::Trust)?;
    Ok(RuntimeTrust {
        trusted: r.state() == RegionTrust::Trusted,
        generation: r.generation().get(),
    })
}

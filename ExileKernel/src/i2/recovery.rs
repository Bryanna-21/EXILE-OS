use super::{
    error::{I2Error, Result},
    route::RouteHandle,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryState {
    Clean,
    MaskRequired,
    DrainRequired,
    ReleaseRequired,
    Failed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryRecord {
    pub route: RouteHandle,
    pub state: RecoveryState,
    pub attempts: u16,
}
impl RecoveryRecord {
    pub fn retry(&mut self) -> Result<RecoveryState> {
        self.attempts = self
            .attempts
            .checked_add(1)
            .ok_or(I2Error::GenerationExhausted)?;
        Ok(self.state)
    }
}

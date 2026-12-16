use super::{
    affinity::Affinity,
    error::{I2Error, Result},
    source::InterruptSource,
    trigger::LineMode,
};
use crate::e2::device_id::DeviceId;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterruptDescriptor {
    source: InterruptSource,
    mode: LineMode,
    affinity: Affinity,
    device: Option<DeviceId>,
}
impl InterruptDescriptor {
    pub fn new(
        source: InterruptSource,
        mode: LineMode,
        affinity: Affinity,
        device: Option<DeviceId>,
    ) -> Result<Self> {
        if matches!(source,InterruptSource::Legacy{irq} if irq>=16 || irq==2)
            || (source.is_message() && !mode.valid_for_message())
        {
            return Err(I2Error::InvalidDescriptor);
        }
        if source.device().is_some() && source.device() != device {
            return Err(I2Error::DeviceMismatch);
        }
        Ok(Self {
            source,
            mode,
            affinity,
            device,
        })
    }
    pub const fn source(&self) -> &InterruptSource {
        &self.source
    }
    pub const fn mode(&self) -> LineMode {
        self.mode
    }
    pub const fn affinity(&self) -> Affinity {
        self.affinity
    }
    pub const fn device(&self) -> Option<DeviceId> {
        self.device
    }
    pub const fn with_affinity(self, affinity: Affinity) -> Self {
        Self { affinity, ..self }
    }
}

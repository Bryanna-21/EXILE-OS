use crate::j4::{
    destination::Destination, identity::SourceId, polarity::Polarity, source_kind::SourceKind,
    trigger::Trigger,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceState {
    Registered,
    Retiring,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceDescriptor {
    pub id: SourceId,
    pub kind: SourceKind,
    pub trigger: Trigger,
    pub polarity: Polarity,
    pub owner: u32,
    pub preferred: Destination,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceRecord {
    pub descriptor: SourceDescriptor,
    pub state: SourceState,
}
impl SourceRecord {
    pub const fn new(descriptor: SourceDescriptor) -> Self {
        Self {
            descriptor,
            state: SourceState::Registered,
        }
    }
}

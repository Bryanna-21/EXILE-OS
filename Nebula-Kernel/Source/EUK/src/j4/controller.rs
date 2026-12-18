use crate::j4::{
    capabilities::Capabilities, controller_kind::ControllerKind, identity::ControllerId,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerState {
    Registered,
    Retiring,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControllerDescriptor {
    pub id: ControllerId,
    pub kind: ControllerKind,
    pub capabilities: Capabilities,
    pub owner: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControllerRecord {
    pub descriptor: ControllerDescriptor,
    pub state: ControllerState,
}
impl ControllerRecord {
    pub const fn new(descriptor: ControllerDescriptor) -> Self {
        Self {
            descriptor,
            state: ControllerState::Registered,
        }
    }
}

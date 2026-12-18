use super::{controller::RoutePlan, descriptor::InterruptDescriptor, destination::Destination};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteState {
    Planned,
    Active,
    Failed,
    Removed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteHandle {
    pub(crate) slot: u16,
    pub(crate) generation: u32,
}
impl RouteHandle {
    pub const fn slot(self) -> u16 { self.slot }
    pub const fn generation(self) -> u32 { self.generation }
}
#[derive(Debug, Clone, Copy)]
pub struct RouteRecord {
    pub(crate) descriptor: InterruptDescriptor,
    pub(crate) vector: u8,
    pub(crate) destination: Destination,
    pub(crate) plan: RoutePlan,
    pub(crate) state: RouteState,
}
impl RouteRecord {
    pub const fn descriptor(&self) -> &InterruptDescriptor {
        &self.descriptor
    }
    pub const fn vector(&self) -> Vector {
        Vector(self.vector)
    }
    pub const fn destination(&self) -> Destination {
        self.destination
    }
    pub const fn state(&self) -> RouteState {
        self.state
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vector(u8);
impl Vector {
    pub const fn new(raw: u8) -> Self {
        Self(raw)
    }
    pub const fn raw(self) -> u8 {
        self.0
    }
}

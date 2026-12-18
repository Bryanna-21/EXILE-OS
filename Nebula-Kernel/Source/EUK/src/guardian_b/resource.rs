use super::ids::ResourceId;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Memory,
    Device,
    Service,
    Data,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resource {
    pub id: ResourceId,
    pub class: Class,
    pub generation: u32,
}
impl Resource {
    pub const fn new(id: ResourceId, class: Class, generation: u32) -> Self {
        Self {
            id,
            class,
            generation,
        }
    }
}

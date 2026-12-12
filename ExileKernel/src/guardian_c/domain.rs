use crate::guardian_b::resource::Class;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Domain {
    Kernel = 0,
    Device = 1,
    Process = 2,
    Service = 3,
}
impl Domain {
    pub const COUNT: usize = 4;
    pub const fn index(self) -> usize {
        self as usize
    }
    pub const fn resource_class(self) -> Class {
        match self {
            Self::Kernel => Class::Memory,
            Self::Device => Class::Device,
            Self::Process => Class::Data,
            Self::Service => Class::Service,
        }
    }
}

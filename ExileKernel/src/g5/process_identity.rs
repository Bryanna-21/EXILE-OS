//! Trusted process identity token; raw ids are supplied only by kernel-side resolvers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProcessIdentity { pid: u64, generation: u32 }
impl ProcessIdentity {
    pub const fn from_kernel(pid: u64, generation: u32) -> Option<Self> { if pid == 0 || generation == 0 { None } else { Some(Self { pid, generation }) } }
    pub const fn pid(self) -> u64 { self.pid }
    pub const fn generation(self) -> u32 { self.generation }
}
pub trait IdentityResolver { fn current_process(&self) -> Option<ProcessIdentity>; }

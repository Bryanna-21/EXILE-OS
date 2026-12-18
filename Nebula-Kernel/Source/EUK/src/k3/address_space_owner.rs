//! K3 address-space ownership facade; D5 owns page tables and mapped frames.
pub use crate::address_space::{
    Access, AddressSpace, Error, FrameAlloc, FrameError, MemError, Perms, PhysMem, Region,
};

//! I2: device interrupt management. Dormant unless explicitly compiled with --i2.
pub mod affinity;
pub mod audit;
pub mod controller;
pub mod descriptor;
pub mod destination;
pub mod error;
pub mod handler;
pub mod manager;
pub mod msi;
pub mod ownership;
pub mod policy;
pub mod registration;
pub mod route;
pub mod source;
pub mod trigger;
pub mod vector_allocator;
pub const HARDWARE_ACTIVATION_PERMITTED: bool = false;
pub const MAX_ROUTES: usize = 128;

//! K4 exposes the existing IPI coordinator and LAPIC owner; no second sender is introduced.
pub use crate::smp::ipi;
pub use crate::smp::local_apic::{Delivery, Lapic, Target};

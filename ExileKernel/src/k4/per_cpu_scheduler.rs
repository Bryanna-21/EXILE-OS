//! K4 scheduler bridge over the existing SMP preemption/timer and kernel scheduler.
pub use crate::smp::{preempt, timer, CpuId};
pub use crate::smp::cpu_local::CpuLocal;

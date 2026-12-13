//! K4 exposes existing SMP preemption/timer accounting; per-CPU runqueues and scheduler migration remain unimplemented.
pub use crate::smp::{preempt, timer, CpuId};
pub use crate::smp::cpu_local::CpuLocal;

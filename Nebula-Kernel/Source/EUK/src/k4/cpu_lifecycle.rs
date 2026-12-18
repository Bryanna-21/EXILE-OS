//! K4 names the existing SMP CPU lifecycle without duplicating AP state machines.
pub use crate::smp::cpu_local::{self, CpuLocal, CpuState};
pub use crate::smp::startup::{self, ap_checkin, region_available, start_all, start_ap, Platform, Report, StartError, Timeouts};
pub use crate::smp::topology::{self, Topology};

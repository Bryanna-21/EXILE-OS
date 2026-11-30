//! SMP subsystem (Mission C5). SPDX-License-Identifier: Apache-2.0
//!
//! Gated: the modules compile into every kernel build, but nothing here runs unless the kernel
//! is built with `build.py --smp` (cfg `euk_smp`) and `kernel.rs` takes the SMP boot path. The
//! default boot is byte-for-byte the uniprocessor path.
//!
//! Ownership map (who may touch what):
//! * `cpu_local`  per-CPU state, GS base, per-CPU GDT/TSS/stacks. Owner of CPU identity.
//! * `topology`   pure MADT -> CPU list validation. No hardware access.
//! * `local_apic` xAPIC/x2APIC access (EOI, ICR). Owner of every LAPIC register write.
//! * `ipi`        vector routing and IPI handlers; sends through `local_apic` only.
//! * `startup`    INIT/SIPI sequencing and AP bring-up accounting.
//! * `ticket_lock`, `preempt`  locking and preemption accounting used by everything else.
//! * `shootdown`  cross-CPU TLB invalidation over `ipi`.
//! * `fpu`        FPU/SSE/XSAVE configuration and per-thread state.
//! * `timer`      TSC/LAPIC-timer calibration and per-CPU tick accounting.
//! * `msi`        MSI message construction and PCI capability programming.
//!
//! Vectors follow the C3 policy in `irq.rs`: 0xF0..=0xF7 IPIs, 0xF8..=0xFE local APIC,
//! 0xFF spurious.
#![allow(dead_code)]
#![allow(clippy::manual_is_multiple_of, clippy::collapsible_if)]

pub mod cpu_local;
pub mod fpu;
pub mod ipi;
pub mod local_apic;
pub mod msi;
pub mod preempt;
pub mod shootdown;
pub mod startup;
pub mod ticket_lock;
pub mod timer;
pub mod topology;

/// Most CPUs the kernel manages. Per-CPU state is statically sized by this.
pub const MAX_CPUS: usize = 8;

/// Logical CPU index. 0 is always the bootstrap processor.
pub type CpuId = u32;

/// Common error type for SMP operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmpError {
    BadCpu,
    NotOnline,
    Timeout,
    Unsupported,
    Hardware,
    Busy,
    InvalidState,
}

//! Mission U4: trap and fault readiness for the high-half kernel.
//! SPDX-License-Identifier: Apache-2.0
//!
//! Evidence for the scope (see `docs/U4_IMPLEMENTATION_PLAN.md`):
//!   * `build.py` still refuses `--high-half` together with `--traps`/`--irq`.
//!   * `stacks::install_bsp(map_limit)` rejects any IST stack above an identity-map bound, which
//!     a high-half image can never satisfy.
//!   * U3 documents that without an IDT a guard-page hit is a triple fault: undiagnosable.
//!
//! U4 therefore adds, without replacing the existing trap machinery (`traps`, `idt`, `gdt`,
//! `stacks`, `exceptions.S`):
//!   * a virtual-address based preflight that proves, against the LIVE U2 page tables, that the
//!     IDT, GDT, TSS, every IST stack and every handler are mapped with the right permissions
//!     (`trap_memory`, `live_check`, `handler_check`);
//!   * a lifecycle state machine for bring-up (`bringup`);
//!   * a pure fault diagnosis layer that turns (vector, error code, CR2, RIP, RSP) into a named
//!     cause using the U2 segment layout and the U3 stack geometry (`pf_error`, `region`,
//!     `cause`, `diagnosis`, `report`);
//!   * hardware glue and boot probes, compiled only into the opt-in `--u4` kernel (`runtime`,
//!     `probes`).
//!
//! Single CPU only. No fault is treated as recoverable: every kernel-mode fault is fatal, and
//! U4 only improves what is reported. Nothing here changes the default, UEFI or plain
//! `--high-half` boot paths.
#![allow(dead_code)]

pub mod bringup;
pub mod cause;
pub mod diagnosis;
pub mod error;
pub mod handler_check;
pub mod live_check;
pub mod pf_error;
pub mod region;
pub mod report;
pub mod trap_memory;
#[cfg(not(test))]
pub mod probes;
#[cfg(not(test))]
pub mod runtime;
#[cfg(test)]
mod tests;

pub use bringup::{Bringup, Phase};
pub use cause::Cause;
pub use diagnosis::{Diagnosis, FaultInput};
pub use error::Error;
pub use region::{Region, RegionMap};

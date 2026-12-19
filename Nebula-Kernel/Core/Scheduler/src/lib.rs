#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]

// The EUK scheduler policy is the selected canonical implementation for Nebula.
// Keep source provenance intact during this first integration boundary; the next
// migration step will relocate these modules after runtime adapters are validated.
#[path = "../../../Source/EUK/src/runqueue.rs"]
pub mod runqueue;
#[path = "../../../Source/EUK/src/thread.rs"]
pub mod thread;
#[path = "../../../Source/EUK/src/sched.rs"]
pub mod sched;

// The architecture-neutral scheduler is now paired with its existing, real
// stack/context dispatcher. These are the EUK D3 implementations, compiled
// from the consolidated Nebula source tree rather than copied or reimplemented.
#[path = "../../../Source/EUK/src/kstack.rs"]
pub mod kstack;
#[path = "../../../Source/EUK/src/kthread.rs"]
pub mod kthread;
#[path = "../../../Source/EUK/src/spin.rs"]
pub mod spin;
#[path = "../../../Source/EUK/src/arch/x86_64/context.rs"]
pub mod context;
#[path = "../../../Source/EUK/src/arch/x86_64/switch.rs"]
pub mod switch;
#[path = "../../../Source/EUK/src/dispatch.rs"]
pub mod dispatch;

pub mod arch;
pub mod omni;
pub mod omni_sleep;
pub mod runtime;

#[cfg(test)]
extern crate std;

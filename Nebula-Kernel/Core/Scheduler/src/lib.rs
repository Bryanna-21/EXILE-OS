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

pub mod arch;
pub mod runtime;

#[cfg(test)]
extern crate std;

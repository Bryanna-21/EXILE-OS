//! Explicit x86-64 context-frame compatibility contract for Nebula.
//!
//! OMNI currently saves RFLAGS in its switch frame. EUK deliberately manages
//! interrupt state outside its switch frame. This module makes the register
//! mapping explicit while keeping RFLAGS separate; it does not perform a
//! context switch and must not be treated as a runtime adapter.

pub mod x86_64;

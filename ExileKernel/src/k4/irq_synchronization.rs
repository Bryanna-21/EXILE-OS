//! IRQ-safe synchronization primitives already implemented by the SMP subsystem.
pub use crate::smp::preempt::{disable, enable, irq_restore, irq_save};
pub use crate::smp::ticket_lock::{TicketGuard, TicketLock};

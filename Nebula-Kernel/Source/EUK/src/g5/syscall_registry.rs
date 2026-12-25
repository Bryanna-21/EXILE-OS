//! Bounded, duplicate-resistant syscall handler registry.
use crate::g5::{
    arguments::SyscallArgs,
    errors::Errno,
    process_identity::ProcessIdentity,
    service::KernelServices,
};

pub type Handler = fn(
    &mut dyn KernelServices,
    ProcessIdentity,
    &SyscallArgs,
) -> Result<u64, Errno>;

#[derive(Clone, Copy)]
struct Entry {
    number: u16,
    handler: Handler,
}

pub struct Registry<const N: usize> {
    entries: [Option<Entry>; N],
    len: usize,
    sealed: bool,
}

impl<const N: usize> Registry<N> {
    pub const fn new() -> Self {
        Self {
            entries: [None; N],
            len: 0,
            sealed: false,
        }
    }

    pub fn register(&mut self, number: u16, handler: Handler) -> Result<(), Errno> {
        if self.sealed {
            return Err(Errno::Permission);
        }

        if number > crate::g5::numbers::MAX
            || crate::g5::numbers::is_reserved(number)
            || crate::g5::numbers::is_b3_ipc(number)
            || crate::g5::numbers::is_d5(number)
        {
            return Err(Errno::Invalid);
        }

        if self.entries.iter().flatten().any(|entry| entry.number == number) {
            return Err(Errno::Busy);
        }

        let slot = self
            .entries
            .iter_mut()
            .find(|entry| entry.is_none())
            .ok_or(Errno::NoMemory)?;
        *slot = Some(Entry { number, handler });
        self.len += 1;
        Ok(())
    }

    pub fn seal(&mut self) {
        self.sealed = true;
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub fn lookup(&self, number: u16) -> Option<Handler> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.number == number)
            .map(|entry| entry.handler)
    }
}

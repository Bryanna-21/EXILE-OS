//! Abstract interrupt-vector reservations; no controller registers are programmed.
use super::{Error, Result};

pub const VECTOR_MIN: u8 = 0x30;
pub const VECTOR_MAX: u8 = 0xef;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VectorLease {
    pub vector: u8,
    pub owner: u32,
    pub generation: u32,
}

pub struct VectorPool<const N: usize> {
    slots: [Option<VectorLease>; N],
    next: u8,
    generation: u32,
}

impl<const N: usize> VectorPool<N> {
    pub const fn new() -> Self {
        Self { slots: [None; N], next: VECTOR_MIN, generation: 1 }
    }

    pub fn allocate(&mut self, owner: u32) -> Result<VectorLease> {
        if owner == 0 {
            return Err(Error::InvalidVector);
        }

        let mut tried = 0usize;
        while tried <= (VECTOR_MAX - VECTOR_MIN) as usize {
            let vector = self.next;
            self.next = if vector == VECTOR_MAX { VECTOR_MIN } else { vector + 1 };
            tried += 1;

            if self.slots.iter().flatten().any(|lease| lease.vector == vector) {
                continue;
            }
            let slot = self.slots.iter().position(Option::is_none).ok_or(Error::VectorExhausted)?;
            let next_generation = self.generation.checked_add(1).ok_or(Error::InvalidState)?;
            let lease = VectorLease { vector, owner, generation: self.generation };
            self.slots[slot] = Some(lease);
            self.generation = next_generation;
            return Ok(lease);
        }

        Err(Error::VectorExhausted)
    }

    pub fn release(&mut self, lease: VectorLease) -> Result<()> {
        let slot = self.slots
            .iter()
            .position(|entry| *entry == Some(lease))
            .ok_or(Error::StaleLease)?;
        self.slots[slot] = None;
        Ok(())
    }

    pub fn owns(&self, lease: VectorLease) -> bool {
        self.slots.iter().any(|entry| *entry == Some(lease))
    }

    pub fn len(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

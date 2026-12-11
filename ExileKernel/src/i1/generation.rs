//! Checked, non-wrapping generations. A slot whose counter is exhausted is retired for good,
//! so a stale handle can never alias a new occupant.
use super::error::{I1Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Generation(u32);

impl Generation {
    pub const FIRST: Generation = Generation(1);
    pub const LAST: Generation = Generation(u32::MAX);
    pub const fn new(value: u32) -> Option<Self> {
        if value == 0 { None } else { Some(Self(value)) }
    }
    pub const fn get(self) -> u32 {
        self.0
    }
    /// `None` on exhaustion: generations never wrap to zero or to an earlier value.
    pub const fn next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(v) => Some(Self(v)),
            None => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotGeneration {
    current: Generation,
    retired: bool,
}

impl SlotGeneration {
    pub const fn new() -> Self {
        Self {
            current: Generation::FIRST,
            retired: false,
        }
    }
    pub const fn starting_at(current: Generation) -> Self {
        Self {
            current,
            retired: false,
        }
    }
    pub const fn current(self) -> Generation {
        self.current
    }
    pub const fn is_retired(self) -> bool {
        self.retired
    }
    pub fn matches(self, generation: Generation) -> bool {
        !self.retired && self.current == generation
    }
    /// Advance after a completed release. On exhaustion the slot is retired permanently and
    /// `GenerationExhausted` is returned; the caller still treats the release itself as done.
    pub fn advance(&mut self) -> Result<()> {
        match self.current.next() {
            Some(next) if !self.retired => {
                self.current = next;
                Ok(())
            }
            _ => {
                self.retired = true;
                Err(I1Error::GenerationExhausted)
            }
        }
    }
}

impl Default for SlotGeneration {
    fn default() -> Self {
        Self::new()
    }
}

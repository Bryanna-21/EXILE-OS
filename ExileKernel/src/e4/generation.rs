//! Monotonic generations for handles and TLB epochs (F4).
//!
//! A generation never wraps: when one would overflow, the owner is retired instead,
//! so an old handle can never become valid again by counter reuse.

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Generation(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationError {
    Exhausted,
}

impl Generation {
    pub const FIRST: Self = Self(1);
    #[cfg(test)]
    pub const fn from_max() -> Self {
        Self(u32::MAX)
    }
    pub const fn get(self) -> u32 {
        self.0
    }
    pub fn next(self) -> Result<Self, GenerationError> {
        self.0
            .checked_add(1)
            .map(Self)
            .ok_or(GenerationError::Exhausted)
    }
}

/// A 64-bit counter used for TLB epochs; bumping past `u64::MAX` is an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Epoch(u64);

impl Epoch {
    pub const ZERO: Self = Self(0);
    pub const fn get(self) -> u64 {
        self.0
    }
    pub fn bump(&mut self) -> Result<Self, GenerationError> {
        self.0 = self.0.checked_add(1).ok_or(GenerationError::Exhausted)?;
        Ok(*self)
    }
    #[cfg(test)]
    pub const fn from_raw(v: u64) -> Self {
        Self(v)
    }
}

/// Per-slot generations; a slot whose generation is exhausted is retired for good.
pub struct SlotGenerations<const N: usize> {
    generations: [Generation; N],
    retired: [bool; N],
}

impl<const N: usize> SlotGenerations<N> {
    pub const fn new() -> Self {
        Self {
            generations: [Generation::FIRST; N],
            retired: [false; N],
        }
    }
    pub fn current(&self, slot: usize) -> Option<Generation> {
        self.generations.get(slot).copied()
    }
    pub fn is_retired(&self, slot: usize) -> bool {
        self.retired.get(slot).copied().unwrap_or(true)
    }
    /// Invalidates every handle issued for `slot`. Returns `Exhausted` (and retires
    /// the slot) when no newer generation exists.
    pub fn advance(&mut self, slot: usize) -> Result<Generation, GenerationError> {
        let g = *self
            .generations
            .get(slot)
            .ok_or(GenerationError::Exhausted)?;
        match g.next() {
            Ok(n) => {
                self.generations[slot] = n;
                Ok(n)
            }
            Err(e) => {
                self.retired[slot] = true;
                Err(e)
            }
        }
    }
    #[cfg(test)]
    pub fn force(&mut self, slot: usize, g: Generation) {
        self.generations[slot] = g;
    }
}

impl<const N: usize> Default for SlotGenerations<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_never_wraps() {
        let last = Generation(u32::MAX);
        assert_eq!(last.next(), Err(GenerationError::Exhausted));
        assert_eq!(Generation::FIRST.next().unwrap().get(), 2);
    }

    #[test]
    fn exhausted_slot_is_retired_not_reused() {
        let mut g = SlotGenerations::<2>::new();
        g.force(1, Generation(u32::MAX));
        assert_eq!(g.advance(1), Err(GenerationError::Exhausted));
        assert!(g.is_retired(1) && !g.is_retired(0));
        assert_eq!(g.advance(0).unwrap().get(), 2);
        assert!(g.is_retired(9), "unknown slots count as retired");
    }

    #[test]
    fn epoch_bump_is_checked() {
        let mut e = Epoch::from_raw(u64::MAX - 1);
        assert_eq!(e.bump().unwrap().get(), u64::MAX);
        assert_eq!(e.bump(), Err(GenerationError::Exhausted));
        assert_eq!(e.get(), u64::MAX, "failed bump leaves the value unchanged");
    }
}

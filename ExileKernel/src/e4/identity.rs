//! Address-space identity: slot + generation handles and the table that issues them.
//!
//! A handle is only valid while its slot is occupied *and* the slot's generation
//! matches. Removing a space advances the generation, so every handle that was ever
//! issued for it becomes stale even if the slot is later reused.
use super::generation::{Generation, SlotGenerations};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpaceHandle {
    slot: u16,
    generation: Generation,
}

impl SpaceHandle {
    pub const fn slot(self) -> u16 {
        self.slot
    }
    pub const fn generation(self) -> Generation {
        self.generation
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandleError {
    /// Slot index is outside the table.
    OutOfRange,
    /// The slot is empty or has been reused since the handle was issued.
    Stale,
    /// No free, non-retired slot.
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertError<E> {
    Table(HandleError),
    Build(E),
}

/// Anything with a distinct page-table root (used for isolation checks).
pub trait HasRoot {
    fn root_physical(&self) -> u64;
}

pub struct SpaceTable<S, const N: usize> {
    slots: [Option<S>; N],
    generations: SlotGenerations<N>,
    live: usize,
}

impl<S, const N: usize> SpaceTable<S, N> {
    pub fn new() -> Self {
        assert!(N <= u16::MAX as usize, "handle slots are 16-bit");
        Self {
            slots: core::array::from_fn(|_| None),
            generations: SlotGenerations::new(),
            live: 0,
        }
    }

    pub const fn live(&self) -> usize {
        self.live
    }

    /// Builds a space for a freshly chosen handle. `build` receives the handle the
    /// space must record as its identity; the table is untouched if it fails.
    pub fn insert_with<E>(
        &mut self,
        build: impl FnOnce(SpaceHandle) -> Result<S, E>,
    ) -> Result<SpaceHandle, InsertError<E>> {
        let slot = (0..N)
            .find(|&i| self.slots[i].is_none() && !self.generations.is_retired(i))
            .ok_or(InsertError::Table(HandleError::Full))?;
        let generation = self
            .generations
            .current(slot)
            .ok_or(InsertError::Table(HandleError::OutOfRange))?;
        let handle = SpaceHandle {
            slot: slot as u16,
            generation,
        };
        let value = build(handle).map_err(InsertError::Build)?;
        self.slots[slot] = Some(value);
        self.live += 1;
        Ok(handle)
    }

    fn check(&self, h: SpaceHandle) -> Result<usize, HandleError> {
        let slot = h.slot as usize;
        if slot >= N {
            return Err(HandleError::OutOfRange);
        }
        if self.slots[slot].is_none() || self.generations.current(slot) != Some(h.generation) {
            return Err(HandleError::Stale);
        }
        Ok(slot)
    }

    pub fn get(&self, h: SpaceHandle) -> Result<&S, HandleError> {
        let slot = self.check(h)?;
        self.slots[slot].as_ref().ok_or(HandleError::Stale)
    }

    pub fn get_mut(&mut self, h: SpaceHandle) -> Result<&mut S, HandleError> {
        let slot = self.check(h)?;
        self.slots[slot].as_mut().ok_or(HandleError::Stale)
    }

    /// Removes the space and invalidates every handle to it.
    pub fn remove(&mut self, h: SpaceHandle) -> Result<S, HandleError> {
        let slot = self.check(h)?;
        let value = self.slots[slot].take().ok_or(HandleError::Stale)?;
        self.live -= 1;
        // An exhausted generation retires the slot; the value is still returned.
        let _ = self.generations.advance(slot);
        Ok(value)
    }

    pub fn handles(&self) -> impl Iterator<Item = SpaceHandle> + '_ {
        (0..N).filter_map(move |i| {
            self.slots[i].as_ref()?;
            Some(SpaceHandle {
                slot: i as u16,
                generation: self.generations.current(i)?,
            })
        })
    }
}

impl<S, const N: usize> Default for SpaceTable<S, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: HasRoot, const N: usize> SpaceTable<S, N> {
    /// Isolation invariant: no two live spaces share a page-table root.
    pub fn roots_distinct(&self) -> bool {
        let mut seen = [0u64; N];
        let mut n = 0;
        for s in self.slots.iter().flatten() {
            let r = s.root_physical();
            if seen[..n].contains(&r) {
                return false;
            }
            seen[n] = r;
            n += 1;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dummy(SpaceHandle, u64);
    impl HasRoot for Dummy {
        fn root_physical(&self) -> u64 {
            self.1
        }
    }

    #[test]
    fn stale_handles_are_rejected_after_removal_and_reuse() {
        let mut t = SpaceTable::<Dummy, 2>::new();
        let a = t.insert_with::<()>(|h| Ok(Dummy(h, 0x1000))).unwrap();
        assert_eq!(t.get(a).unwrap().0, a);
        t.remove(a).unwrap();
        assert_eq!(t.get(a).err(), Some(HandleError::Stale));
        let b = t.insert_with::<()>(|h| Ok(Dummy(h, 0x2000))).unwrap();
        assert_eq!(b.slot(), a.slot(), "slot reused");
        assert_ne!(b.generation(), a.generation());
        assert_eq!(
            t.get(a).err(),
            Some(HandleError::Stale),
            "old handle stays dead"
        );
        assert_eq!(t.remove(a).err(), Some(HandleError::Stale));
        assert!(t.get(b).is_ok());
    }

    #[test]
    fn failed_build_changes_nothing_and_full_is_reported() {
        let mut t = SpaceTable::<Dummy, 1>::new();
        assert_eq!(
            t.insert_with(|_| Err::<Dummy, _>(7)),
            Err(InsertError::Build(7))
        );
        assert_eq!(t.live(), 0);
        let a = t.insert_with::<()>(|h| Ok(Dummy(h, 1))).unwrap();
        assert_eq!(
            t.insert_with::<()>(|h| Ok(Dummy(h, 2))),
            Err(InsertError::Table(HandleError::Full))
        );
        let forged = SpaceHandle {
            slot: 5,
            generation: a.generation(),
        };
        assert_eq!(t.get(forged).err(), Some(HandleError::OutOfRange));
    }

    #[test]
    fn isolation_requires_distinct_roots() {
        let mut t = SpaceTable::<Dummy, 3>::new();
        t.insert_with::<()>(|h| Ok(Dummy(h, 0x1000))).unwrap();
        t.insert_with::<()>(|h| Ok(Dummy(h, 0x2000))).unwrap();
        assert!(t.roots_distinct());
        t.insert_with::<()>(|h| Ok(Dummy(h, 0x1000))).unwrap();
        assert!(!t.roots_distinct());
        assert_eq!(t.handles().count(), 3);
    }

    #[test]
    fn exhausted_generation_retires_the_slot() {
        let mut t = SpaceTable::<Dummy, 1>::new();
        let a = t.insert_with::<()>(|h| Ok(Dummy(h, 1))).unwrap();
        t.generations.force(0, Generation::from_max());
        let a2 = SpaceHandle {
            slot: 0,
            generation: Generation::from_max(),
        };
        let _ = a;
        t.remove(a2).unwrap();
        assert_eq!(
            t.insert_with::<()>(|h| Ok(Dummy(h, 1))),
            Err(InsertError::Table(HandleError::Full)),
            "retired slot is never reused"
        );
    }
}

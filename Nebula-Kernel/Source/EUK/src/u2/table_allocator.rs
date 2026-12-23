//! Page-table frame ownership (U2).
//!
//! `TableFrames` wraps any D5 `FrameAlloc` (the kernel instance is backed by the one
//! `frame_alloc::FrameAllocator`, see `boot_adapter::KernelFrames`) and records EVERY frame it
//! hands out. A frame is zeroed before use, must be page aligned, below the architectural limit
//! and outside an optional exclusion (the kernel image), and can never be recorded twice.
//! Rollback (`truncate_to`) returns exactly the frames taken after a mark; nothing else.
use super::Error;
use super::ranges::{PAGE, PHYS_LIMIT};
use crate::d5_address_space::{FrameAlloc, PhysMem};
use crate::nebula_memory_contract::FrameAddr;
use crate::range::PhysRange;

pub struct TableFrames<F: FrameAlloc, const N: usize> {
    frames: F,
    owned: [u64; N],
    len: usize,
    exclude: Option<PhysRange>,
}

impl<F: FrameAlloc, const N: usize> TableFrames<F, N> {
    pub fn new(frames: F) -> Self {
        Self {
            frames,
            owned: [0; N],
            len: 0,
            exclude: None,
        }
    }

    /// Frames inside `r` are never accepted as page tables.
    pub fn with_exclusion(mut self, r: PhysRange) -> Self {
        self.exclude = Some(r);
        self
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn owns(&self, pa: u64) -> bool {
        self.owned[..self.len].contains(&pa)
    }

    /// True if `pa` was recorded at or after position `mark`.
    pub fn owns_since(&self, mark: usize, pa: u64) -> bool {
        self.owned[mark.min(self.len)..self.len].contains(&pa)
    }

    pub fn iter(&self) -> impl Iterator<Item = u64> + '_ {
        self.owned[..self.len].iter().copied()
    }

    pub fn allocator_mut(&mut self) -> &mut F {
        &mut self.frames
    }

    pub fn into_allocator(self) -> F {
        self.frames
    }

    /// Allocates, validates, zeroes and records one table frame.
    pub fn alloc<M: PhysMem>(&mut self, mem: &mut M) -> Result<u64, Error> {
        if self.len == N {
            return Err(Error::OutOfFrames);
        }
        // Preserve typed provider failures (notably Misaligned) instead of flattening every
        // allocation error into OutOfFrames. This keeps the D5/Nebula contract observable.
        let frame = self.frames.allocate_frame().map_err(Error::from)?;
        let pa = frame.get();
        let bad = if pa == 0 || pa & (PAGE - 1) != 0 {
            Some(Error::Unaligned)
        } else if pa >= PHYS_LIMIT - PAGE {
            Some(Error::PhysTooWide)
        } else if self
            .exclude
            .is_some_and(|r| r.start() < pa + PAGE && pa < r.end())
        {
            Some(Error::PhysUnsafe)
        } else {
            None
        };
        if let Some(error) = bad {
            let _ = self.frames.release_frame(frame);
            return Err(error);
        }
        if self.owns(pa) {
            // The allocator handed out a frame we already own: never release it.
            return Err(Error::TableCorrupt);
        }
        if mem.zero_frame(frame).is_err() {
            let _ = self.frames.release_frame(frame);
            return Err(Error::PhysAccess);
        }
        self.owned[self.len] = pa;
        self.len += 1;
        Ok(pa)
    }

    /// Returns every frame recorded after position `mark` to the allocator (newest first).
    pub fn truncate_to(&mut self, mark: usize) -> Result<(), Error> {
        if mark > self.len {
            return Err(Error::TableCorrupt);
        }
        while self.len > mark {
            let last = self.len - 1;
            let pa = self.owned[last];
            let frame = FrameAddr::new(pa).map_err(|_| Error::TableCorrupt)?;
            if self.frames.release_frame(frame).is_err() {
                return Err(Error::TableCorrupt);
            }
            self.owned[last] = 0;
            self.len = last;
        }
        Ok(())
    }

    pub fn release_all(&mut self) -> Result<(), Error> {
        self.truncate_to(0)
    }
}

//! EUK fixed-capacity kernel heap. First-fit, no_std, fixed metadata, BSP-only.
//! The caller must serialize access until a real allocator lock is integrated.
#[cfg(test)]
extern crate std;
use core::{alloc::Layout, ptr::NonNull};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeapError {
    NotInitialized,
    AlreadyInitialized,
    InvalidRegion,
    InvalidLayout,
    OutOfMemory,
    MetadataExhausted,
    GenerationExhausted,
    InvalidAllocation,
    WrongLayout,
    Overflow,
    Corrupt,
    LiveAllocations,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Block {
    offset: usize,
    len: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Used {
    block: Block,
    requested: usize,
    align: usize,
    generation: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeapAllocation {
    block: Block,
    requested: usize,
    align: usize,
    generation: u32,
}
impl HeapAllocation {
    fn pointer(self, base: NonNull<u8>) -> Option<NonNull<u8>> {
        NonNull::new(base.as_ptr().wrapping_add(self.block.offset))
    }
    pub const fn requested_size(self) -> usize {
        self.requested
    }
    pub const fn alignment(self) -> usize {
        self.align
    }
    pub const fn generation(self) -> u32 {
        self.generation
    }
}
pub struct Heap<const F: usize, const A: usize> {
    base: *mut u8,
    bytes: usize,
    free: [Option<Block>; F],
    free_len: usize,
    used: [Option<Used>; A],
    next_generation: u32,
    generation_exhausted: bool,
}
impl<const F: usize, const A: usize> Heap<F, A> {
    pub const fn new() -> Self {
        Self {
            base: core::ptr::null_mut(),
            bytes: 0,
            free: [None; F],
            free_len: 0,
            used: [None; A],
            next_generation: 1,
            generation_exhausted: false,
        }
    }
    /// # Safety
    /// base..base+bytes must be valid, writable, exclusively owned mapped memory
    /// for the heap lifetime, and must not alias this heap's metadata.
    pub unsafe fn initialize(&mut self, base: NonNull<u8>, bytes: usize) -> Result<(), HeapError> {
        if self.is_initialized() {
            return Err(HeapError::AlreadyInitialized);
        }
        if bytes == 0 || F == 0 || A == 0 || (base.as_ptr() as usize).checked_add(bytes).is_none() {
            return Err(HeapError::InvalidRegion);
        }
        self.base = base.as_ptr();
        self.bytes = bytes;
        self.free = [None; F];
        self.free[0] = Some(Block {
            offset: 0,
            len: bytes,
        });
        self.free_len = 1;
        self.used = [None; A];
        // Preserve the generation epoch across shutdown/reinitialization. Resetting
        // it would make an old copied token valid again after the same arena is reused.
        Ok(())
    }
    pub const fn is_initialized(&self) -> bool {
        !self.base.is_null() && self.bytes != 0
    }
    pub(crate) fn owns_backing(&self, base: NonNull<u8>, bytes: usize) -> bool {
        self.is_initialized() && self.base == base.as_ptr() && self.bytes == bytes
    }
    #[cfg(test)]
    fn force_generation_for_test(&mut self, generation: u32) {
        self.next_generation = generation;
        self.generation_exhausted = false;
    }
    pub const fn capacity(&self) -> usize {
        self.bytes
    }
    pub fn live_allocations(&self) -> usize {
        self.used.iter().flatten().count()
    }
    pub fn allocated_bytes(&self) -> Result<usize, HeapError> {
        if !self.is_initialized() {
            return Err(HeapError::NotInitialized);
        }
        self.used.iter().flatten().try_fold(0usize, |s, b| {
            s.checked_add(b.block.len).ok_or(HeapError::Overflow)
        })
    }
    pub fn free_bytes(&self) -> Result<usize, HeapError> {
        if !self.is_initialized() {
            return Err(HeapError::NotInitialized);
        }
        if self.free_len > F {
            return Err(HeapError::Corrupt);
        }
        self.free[..self.free_len]
            .iter()
            .flatten()
            .try_fold(0usize, |s, b| {
                s.checked_add(b.len).ok_or(HeapError::Overflow)
            })
    }
    pub fn allocate(&mut self, layout: Layout) -> Result<HeapAllocation, HeapError> {
        if !self.is_initialized() {
            return Err(HeapError::NotInitialized);
        }
        self.audit()?;
        let align = layout.align();
        if !align.is_power_of_two() {
            return Err(HeapError::InvalidLayout);
        }
        if self.generation_exhausted {
            return Err(HeapError::GenerationExhausted);
        }
        let slot = self
            .used
            .iter()
            .position(Option::is_none)
            .ok_or(HeapError::MetadataExhausted)?;
        let len = layout.size().max(1);
        let base = self.base as usize;
        let mut choice = None;
        for (i, entry) in self.free[..self.free_len].iter().enumerate() {
            let b = entry.ok_or(HeapError::Corrupt)?;
            let end = b.offset.checked_add(b.len).ok_or(HeapError::Corrupt)?;
            let absolute = base.checked_add(b.offset).ok_or(HeapError::Overflow)?;
            let aligned =
                absolute.checked_add(align - 1).ok_or(HeapError::Overflow)? & !(align - 1);
            let off = aligned.checked_sub(base).ok_or(HeapError::Corrupt)?;
            let alloc_end = off.checked_add(len).ok_or(HeapError::Overflow)?;
            if off >= b.offset && alloc_end <= end {
                choice = Some((i, b, off, alloc_end));
                break;
            }
        }
        let (index, old, off, end) = choice.ok_or(HeapError::OutOfMemory)?;
        let prefix = off.checked_sub(old.offset).ok_or(HeapError::Corrupt)?;
        let suffix = old
            .offset
            .checked_add(old.len)
            .and_then(|e| e.checked_sub(end))
            .ok_or(HeapError::Corrupt)?;
        let count = self.free_len - 1
            + (if prefix != 0 { 1 } else { 0 })
            + (if suffix != 0 { 1 } else { 0 });
        if count > F {
            return Err(HeapError::MetadataExhausted);
        }
        let mut next = [None; F];
        let mut n = 0;
        for i in 0..self.free_len {
            if i != index {
                next[n] = self.free[i];
                n += 1;
            } else {
                if prefix != 0 {
                    next[n] = Some(Block {
                        offset: old.offset,
                        len: prefix,
                    });
                    n += 1;
                }
                if suffix != 0 {
                    next[n] = Some(Block {
                        offset: end,
                        len: suffix,
                    });
                    n += 1;
                }
            }
        }
        if n != count {
            return Err(HeapError::Corrupt);
        }
        let generation = self.next_generation;
        let block = Block { offset: off, len };
        let token = HeapAllocation {
            block,
            requested: layout.size(),
            align,
            generation,
        };
        self.free = next;
        self.free_len = n;
        self.used[slot] = Some(Used {
            block,
            requested: layout.size(),
            align,
            generation,
        });
        if generation == u32::MAX {
            self.generation_exhausted = true;
        } else {
            self.next_generation = generation + 1;
        }
        Ok(token)
    }
    pub fn allocation_pointer(&self, token: HeapAllocation) -> Result<NonNull<u8>, HeapError> {
        if !self.is_initialized() {
            return Err(HeapError::NotInitialized);
        }
        self.audit()?;
        let live = self.used.iter().flatten().any(|u| {
            u.block == token.block
                && u.requested == token.requested
                && u.align == token.align
                && u.generation == token.generation
        });
        if !live {
            return Err(HeapError::InvalidAllocation);
        }
        token
            .pointer(NonNull::new(self.base).ok_or(HeapError::NotInitialized)?)
            .ok_or(HeapError::Overflow)
    }
    pub fn deallocate(&mut self, token: HeapAllocation) -> Result<(), HeapError> {
        if !self.is_initialized() {
            return Err(HeapError::NotInitialized);
        }
        self.audit()?;
        let slot = self
            .used
            .iter()
            .position(|v| {
                v.is_some_and(|u| {
                    u.block == token.block
                        && u.requested == token.requested
                        && u.align == token.align
                        && u.generation == token.generation
                })
            })
            .ok_or_else(|| {
                if self.used.iter().flatten().any(|u| {
                    u.block.offset == token.block.offset && u.generation == token.generation
                }) {
                    HeapError::WrongLayout
                } else {
                    HeapError::InvalidAllocation
                }
            })?;
        self.insert_free(token.block, Some(slot))?;
        self.used[slot] = None;
        Ok(())
    }
    fn insert_free(&mut self, block: Block, ignored_used: Option<usize>) -> Result<(), HeapError> {
        if self.free_len > F {
            return Err(HeapError::Corrupt);
        }
        let end = block
            .offset
            .checked_add(block.len)
            .ok_or(HeapError::Overflow)?;
        if block.len == 0 || end > self.bytes {
            return Err(HeapError::Corrupt);
        }
        for b in self.free[..self.free_len].iter().flatten() {
            let e = b.offset.checked_add(b.len).ok_or(HeapError::Corrupt)?;
            if block.offset < e && b.offset < end {
                return Err(HeapError::Corrupt);
            }
        }
        for (i, entry) in self.used.iter().enumerate() {
            if ignored_used == Some(i) {
                continue;
            }
            if let Some(u) = entry {
                let e = u
                    .block
                    .offset
                    .checked_add(u.block.len)
                    .ok_or(HeapError::Corrupt)?;
                if block.offset < e && u.block.offset < end {
                    return Err(HeapError::Corrupt);
                }
            }
        }
        // Coalesce in-place when a neighbour exists. This also permits freeing
        // when the free-range metadata array is full.
        let left = self.free[..self.free_len]
            .iter()
            .position(|v| v.is_some_and(|b| b.offset.checked_add(b.len) == Some(block.offset)));
        let right = self.free[..self.free_len]
            .iter()
            .position(|v| v.is_some_and(|b| b.offset == end));
        if let Some(li) = left {
            let l = self.free[li].ok_or(HeapError::Corrupt)?;
            let mut merged_len = l.len.checked_add(block.len).ok_or(HeapError::Overflow)?;
            if let Some(ri) = right {
                if ri == li {
                    return Err(HeapError::Corrupt);
                }
                let r = self.free[ri].ok_or(HeapError::Corrupt)?;
                merged_len = merged_len.checked_add(r.len).ok_or(HeapError::Overflow)?;
                let mut next = self.free;
                next[li] = Some(Block {
                    offset: l.offset,
                    len: merged_len,
                });
                for i in ri..self.free_len - 1 {
                    next[i] = next[i + 1];
                }
                next[self.free_len - 1] = None;
                self.free = next;
                self.free_len -= 1;
            } else {
                self.free[li] = Some(Block {
                    offset: l.offset,
                    len: merged_len,
                });
            }
            return Ok(());
        }
        if let Some(ri) = right {
            let r = self.free[ri].ok_or(HeapError::Corrupt)?;
            let merged_len = block.len.checked_add(r.len).ok_or(HeapError::Overflow)?;
            self.free[ri] = Some(Block {
                offset: block.offset,
                len: merged_len,
            });
            return Ok(());
        }
        if self.free_len >= F {
            return Err(HeapError::MetadataExhausted);
        }
        let mut next = self.free;
        let mut n = self.free_len;
        let pos = next[..n]
            .iter()
            .position(|v| v.is_some_and(|b| b.offset > block.offset))
            .unwrap_or(n);
        for i in (pos..n).rev() {
            next[i + 1] = next[i];
        }
        next[pos] = Some(block);
        n += 1;
        let mut i = 0;
        while i + 1 < n {
            let a = next[i].ok_or(HeapError::Corrupt)?;
            let b = next[i + 1].ok_or(HeapError::Corrupt)?;
            let ae = a.offset.checked_add(a.len).ok_or(HeapError::Corrupt)?;
            if ae > b.offset {
                return Err(HeapError::Corrupt);
            }
            if ae == b.offset {
                next[i] = Some(Block {
                    offset: a.offset,
                    len: a.len.checked_add(b.len).ok_or(HeapError::Overflow)?,
                });
                for j in i + 1..n - 1 {
                    next[j] = next[j + 1];
                }
                n -= 1;
                next[n] = None;
            } else {
                i += 1;
            }
        }
        self.free = next;
        self.free_len = n;
        Ok(())
    }
    pub fn reallocate(
        &mut self,
        old: HeapAllocation,
        layout: Layout,
    ) -> Result<HeapAllocation, HeapError> {
        if !self.is_initialized() {
            return Err(HeapError::NotInitialized);
        }
        self.audit()?;
        if !self.used.iter().flatten().any(|u| {
            u.block == old.block
                && u.requested == old.requested
                && u.align == old.align
                && u.generation == old.generation
        }) {
            return Err(HeapError::InvalidAllocation);
        }

        // Preserve allocator metadata so every failure leaves the old token live
        // and the arena's ownership map unchanged. Destination bytes may have
        // been written, but that region was free before this operation.
        let old_free = self.free;
        let old_free_len = self.free_len;
        let old_used = self.used;
        let old_next_generation = self.next_generation;
        let old_generation_exhausted = self.generation_exhausted;

        let new = self.allocate(layout)?;
        let base = match NonNull::new(self.base) {
            Some(base) => base,
            None => {
                self.free = old_free;
                self.free_len = old_free_len;
                self.used = old_used;
                self.next_generation = old_next_generation;
                self.generation_exhausted = old_generation_exhausted;
                return Err(HeapError::NotInitialized);
            }
        };
        let src = match old.pointer(base) {
            Some(pointer) => pointer,
            None => {
                self.free = old_free;
                self.free_len = old_free_len;
                self.used = old_used;
                self.next_generation = old_next_generation;
                self.generation_exhausted = old_generation_exhausted;
                return Err(HeapError::Corrupt);
            }
        };
        let dst = match new.pointer(base) {
            Some(pointer) => pointer,
            None => {
                self.free = old_free;
                self.free_len = old_free_len;
                self.used = old_used;
                self.next_generation = old_next_generation;
                self.generation_exhausted = old_generation_exhausted;
                return Err(HeapError::Corrupt);
            }
        };
        // SAFETY: both tokens are live disjoint extents in this heap.
        unsafe {
            core::ptr::copy_nonoverlapping(
                src.as_ptr(),
                dst.as_ptr(),
                old.requested.min(layout.size()),
            )
        };
        if let Err(error) = self.deallocate(old) {
            self.free = old_free;
            self.free_len = old_free_len;
            self.used = old_used;
            self.next_generation = old_next_generation;
            self.generation_exhausted = old_generation_exhausted;
            return Err(error);
        }
        Ok(new)
    }
    pub fn audit(&self) -> Result<(), HeapError> {
        if !self.is_initialized() {
            return Err(HeapError::NotInitialized);
        }
        if self.free_len > F || (self.base as usize).checked_add(self.bytes).is_none() {
            return Err(HeapError::Corrupt);
        }
        let mut total = 0usize;
        let mut prev = None;
        for entry in &self.free[..self.free_len] {
            let b = entry.ok_or(HeapError::Corrupt)?;
            let e = b.offset.checked_add(b.len).ok_or(HeapError::Corrupt)?;
            if b.len == 0 || e > self.bytes || prev.is_some_and(|p| b.offset <= p) {
                return Err(HeapError::Corrupt);
            }
            prev = Some(e);
            total = total.checked_add(b.len).ok_or(HeapError::Overflow)?;
            for u in self.used.iter().flatten() {
                let ue = u
                    .block
                    .offset
                    .checked_add(u.block.len)
                    .ok_or(HeapError::Corrupt)?;
                if b.offset < ue && u.block.offset < e {
                    return Err(HeapError::Corrupt);
                }
            }
        }
        let mut allocated = 0usize;
        for (i, entry) in self.used.iter().enumerate() {
            let Some(u) = entry else { continue };
            let e = u
                .block
                .offset
                .checked_add(u.block.len)
                .ok_or(HeapError::Corrupt)?;
            let addr = (self.base as usize)
                .checked_add(u.block.offset)
                .ok_or(HeapError::Overflow)?;
            if u.block.len == 0
                || u.requested > u.block.len
                || e > self.bytes
                || u.generation == 0
                || !u.align.is_power_of_two()
                || addr % u.align != 0
            {
                return Err(HeapError::Corrupt);
            }
            allocated = allocated
                .checked_add(u.block.len)
                .ok_or(HeapError::Overflow)?;
            for v in self.used.iter().skip(i + 1).flatten() {
                let ve = v
                    .block
                    .offset
                    .checked_add(v.block.len)
                    .ok_or(HeapError::Corrupt)?;
                if u.block.offset < ve && v.block.offset < e || u.generation == v.generation {
                    return Err(HeapError::Corrupt);
                }
            }
        }
        if total.checked_add(allocated) != Some(self.bytes) {
            return Err(HeapError::Corrupt);
        }
        Ok(())
    }
    pub fn shutdown(&mut self) -> Result<(), HeapError> {
        if !self.is_initialized() {
            return Err(HeapError::NotInitialized);
        }
        if self.live_allocations() != 0 {
            return Err(HeapError::LiveAllocations);
        }
        self.audit()?;
        if self.free_bytes()? != self.bytes {
            return Err(HeapError::Corrupt);
        }
        self.base = core::ptr::null_mut();
        self.bytes = 0;
        self.free = [None; F];
        self.free_len = 0;
        self.used = [None; A];
        Ok(())
    }
}
impl<const F: usize, const A: usize> Default for Heap<F, A> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{alloc, dealloc};
    struct Region(*mut u8, Layout);
    impl Region {
        fn new(size: usize) -> Self {
            let l = Layout::from_size_align(size, 4096).unwrap();
            let p = unsafe { alloc(l) };
            assert!(!p.is_null());
            Self(p, l)
        }
        fn base(&self) -> NonNull<u8> {
            NonNull::new(self.0).unwrap()
        }
    }
    impl Drop for Region {
        fn drop(&mut self) {
            unsafe { dealloc(self.0, self.1) }
        }
    }
    #[test]
    fn align_split_and_recover() {
        let r = Region::new(8192);
        let mut h = Heap::<16, 16>::new();
        unsafe { h.initialize(r.base(), 8192).unwrap() };
        let mut v = std::vec::Vec::new();
        for (s, a) in [
            (0, 1),
            (1, 1),
            (7, 2),
            (13, 4),
            (31, 8),
            (80, 16),
            (100, 4096),
        ] {
            let t = h.allocate(Layout::from_size_align(s, a).unwrap()).unwrap();
            assert_eq!(h.allocation_pointer(t).unwrap().as_ptr() as usize % a, 0);
            v.push(t);
            h.audit().unwrap();
        }
        for t in v {
            h.deallocate(t).unwrap();
            h.audit().unwrap();
        }
        assert_eq!(h.free_bytes().unwrap(), 8192);
    }
    #[test]
    fn failure_is_transactional() {
        let r = Region::new(64);
        let mut h = Heap::<4, 4>::new();
        unsafe { h.initialize(r.base(), 64).unwrap() };
        assert_eq!(
            h.allocate(Layout::from_size_align(128, 8).unwrap()),
            Err(HeapError::OutOfMemory)
        );
        assert_eq!(h.free_bytes().unwrap(), 64);
        h.audit().unwrap();
    }
    #[test]
    fn stale_double_free_and_wrong_layout_rejected() {
        let r = Region::new(256);
        let mut h = Heap::<8, 8>::new();
        unsafe { h.initialize(r.base(), 256).unwrap() };

        let a = h.allocate(Layout::from_size_align(32, 8).unwrap()).unwrap();
        h.deallocate(a).unwrap();

        assert_eq!(h.deallocate(a), Err(HeapError::InvalidAllocation));

        let b = h.allocate(Layout::from_size_align(32, 8).unwrap()).unwrap();
        assert_ne!(a.generation(), b.generation());

        let wrong_layout = HeapAllocation {
            requested: b.requested + 1,
            ..b
        };
        assert_eq!(h.deallocate(wrong_layout), Err(HeapError::WrongLayout));

        assert_eq!(h.deallocate(a), Err(HeapError::InvalidAllocation));
        h.deallocate(b).unwrap();
        h.audit().unwrap();
    }
    #[test]
    fn page_sized_and_large_allocations_stay_in_bounds() {
        let r = Region::new(16 * 1024);
        let mut h = Heap::<16, 16>::new();
        unsafe { h.initialize(r.base(), 16 * 1024).unwrap() };
        let page = h
            .allocate(Layout::from_size_align(4096, 4096).unwrap())
            .unwrap();
        let large = h
            .allocate(Layout::from_size_align(8 * 1024, 64).unwrap())
            .unwrap();
        let p = h.allocation_pointer(page).unwrap().as_ptr() as usize;
        let q = h.allocation_pointer(large).unwrap().as_ptr() as usize;
        assert!(p >= r.0 as usize && p + 4096 <= r.0 as usize + 16 * 1024);
        assert!(q >= r.0 as usize && q + 8 * 1024 <= r.0 as usize + 16 * 1024);
        h.audit().unwrap();
        h.deallocate(page).unwrap();
        h.deallocate(large).unwrap();
        assert_eq!(h.free_bytes().unwrap(), 16 * 1024);
    }

    #[test]
    fn realloc_copies_data() {
        let r = Region::new(512);
        let mut h = Heap::<8, 8>::new();
        unsafe { h.initialize(r.base(), 512).unwrap() };
        let a = h.allocate(Layout::from_size_align(16, 8).unwrap()).unwrap();
        let p = h.allocation_pointer(a).unwrap();
        unsafe { core::ptr::write_bytes(p.as_ptr(), 0x5a, 16) };
        let b = h
            .reallocate(a, Layout::from_size_align(64, 16).unwrap())
            .unwrap();
        let q = h.allocation_pointer(b).unwrap();
        for i in 0..16 {
            assert_eq!(unsafe { q.as_ptr().add(i).read() }, 0x5a);
        }
        h.audit().unwrap();
    }
    #[test]
    fn deterministic_fragmentation_stress_and_recovery() {
        let r = Region::new(64 * 1024);
        let mut h = Heap::<128, 128>::new();
        unsafe { h.initialize(r.base(), 64 * 1024).unwrap() };
        let mut slots = std::vec![None; 64];
        let mut state = 0xC0FFEEu32;
        for _ in 0..5000 {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let index = (state as usize) % slots.len();
            if let Some(token) = slots[index].take() {
                h.deallocate(token).unwrap();
            } else {
                let size = ((state >> 8) as usize % 768) + 1;
                let align = 1usize << (((state >> 20) as usize) % 7);
                let before_free = h.free_bytes().unwrap();
                let before_live = h.live_allocations();
                match Layout::from_size_align(size, align)
                    .ok()
                    .and_then(|l| h.allocate(l).ok())
                {
                    Some(token) => slots[index] = Some(token),
                    None => {
                        assert_eq!(h.free_bytes().unwrap(), before_free);
                        assert_eq!(h.live_allocations(), before_live);
                    }
                }
            }
            h.audit().unwrap();
        }
        for token in slots.into_iter().flatten() {
            h.deallocate(token).unwrap();
        }
        h.audit().unwrap();
        assert_eq!(h.free_bytes().unwrap(), 64 * 1024);
        assert_eq!(h.live_allocations(), 0);
    }

    #[test]
    fn generation_never_wraps_or_reuses() {
        let r = Region::new(256);
        let mut h = Heap::<8, 8>::new();
        unsafe { h.initialize(r.base(), 256).unwrap() };
        h.force_generation_for_test(u32::MAX);
        let a = h.allocate(Layout::from_size_align(8, 8).unwrap()).unwrap();
        assert_eq!(a.generation(), u32::MAX);
        h.deallocate(a).unwrap();
        assert_eq!(
            h.allocate(Layout::from_size_align(8, 8).unwrap()),
            Err(HeapError::GenerationExhausted)
        );
        h.audit().unwrap();
    }

    #[test]
    fn stale_token_rejected_after_shutdown_and_reinitialize() {
        let r = Region::new(256);
        let mut h = Heap::<8, 8>::new();
        unsafe { h.initialize(r.base(), 256).unwrap() };
        let stale = h.allocate(Layout::from_size_align(16, 8).unwrap()).unwrap();
        h.deallocate(stale).unwrap();
        h.shutdown().unwrap();
        unsafe { h.initialize(r.base(), 256).unwrap() };
        let current = h.allocate(Layout::from_size_align(16, 8).unwrap()).unwrap();
        assert_ne!(stale.generation(), current.generation());
        assert_eq!(h.deallocate(stale), Err(HeapError::InvalidAllocation));
        h.deallocate(current).unwrap();
        h.audit().unwrap();
    }

    #[test]
    fn failed_reallocate_restores_old_allocation_and_metadata() {
        let r = Region::new(128);
        let mut h = Heap::<1, 4>::new();
        unsafe { h.initialize(r.base(), 128).unwrap() };
        let old = h.allocate(Layout::from_size_align(16, 8).unwrap()).unwrap();
        let before_free = h.free_bytes().unwrap();
        let before_live = h.live_allocations();
        // The replacement fits in the tail, but freeing the old block would
        // require a second free-range slot. Reallocation must roll back fully.
        assert_eq!(
            h.reallocate(old, Layout::from_size_align(32, 8).unwrap()),
            Err(HeapError::MetadataExhausted)
        );
        assert_eq!(h.free_bytes().unwrap(), before_free);
        assert_eq!(h.live_allocations(), before_live);
        assert!(h.allocation_pointer(old).is_ok());
        h.audit().unwrap();
    }

    #[test]
    fn metadata_limit_and_shutdown() {
        let r = Region::new(256);
        let mut h = Heap::<1, 1>::new();
        unsafe { h.initialize(r.base(), 256).unwrap() };
        let a = h.allocate(Layout::from_size_align(16, 8).unwrap()).unwrap();
        assert_eq!(
            h.allocate(Layout::from_size_align(16, 8).unwrap()),
            Err(HeapError::MetadataExhausted)
        );
        assert_eq!(h.shutdown(), Err(HeapError::LiveAllocations));
        h.deallocate(a).unwrap();
        h.shutdown().unwrap();
    }

    #[test]
    fn every_power_of_two_alignment_up_to_a_page_is_honoured() {
        let r = Region::new(64 * 1024);
        let mut h = Heap::<64, 64>::new();
        unsafe { h.initialize(r.base(), 64 * 1024).unwrap() };
        let mut live = std::vec::Vec::new();
        for shift in 0..=12 {
            let align = 1usize << shift;
            for size in [1usize, align, align + 1] {
                let t = h
                    .allocate(Layout::from_size_align(size, align).unwrap())
                    .unwrap();
                let p = h.allocation_pointer(t).unwrap().as_ptr() as usize;
                assert_eq!(p % align, 0, "align {align} size {size}");
                assert!(p >= r.0 as usize && p + size <= r.0 as usize + 64 * 1024);
                assert_eq!(t.alignment(), align);
                assert_eq!(t.requested_size(), size);
                live.push(t);
                h.audit().unwrap();
            }
        }
        // No two live extents overlap.
        let mut spans: std::vec::Vec<(usize, usize)> = live
            .iter()
            .map(|t| {
                let p = h.allocation_pointer(*t).unwrap().as_ptr() as usize;
                (p, p + t.requested_size())
            })
            .collect();
        spans.sort();
        assert!(spans.windows(2).all(|w| w[0].1 <= w[1].0));
        for t in live {
            h.deallocate(t).unwrap();
        }
        assert_eq!(h.free_bytes().unwrap(), 64 * 1024);
    }

    #[test]
    fn checkerboard_fragmentation_blocks_large_requests_until_coalesced() {
        let r = Region::new(4096);
        let mut h = Heap::<64, 64>::new();
        unsafe { h.initialize(r.base(), 4096).unwrap() };
        let mut blocks = std::vec::Vec::new();
        for _ in 0..32 {
            blocks.push(
                h.allocate(Layout::from_size_align(128, 1).unwrap())
                    .unwrap(),
            );
        }
        assert_eq!(h.free_bytes().unwrap(), 0);
        // Free every other block: 2 KiB free in 16 separate 128-byte holes.
        for (i, t) in blocks.iter().enumerate() {
            if i % 2 == 0 {
                h.deallocate(*t).unwrap();
            }
        }
        h.audit().unwrap();
        assert_eq!(h.free_bytes().unwrap(), 2048);
        assert_eq!(
            h.allocate(Layout::from_size_align(256, 1).unwrap()),
            Err(HeapError::OutOfMemory),
            "enough free bytes in total, but no contiguous hole"
        );
        assert_eq!(
            h.free_bytes().unwrap(),
            2048,
            "failed request changed nothing"
        );
        // A hole-sized request still succeeds.
        let hole = h
            .allocate(Layout::from_size_align(128, 1).unwrap())
            .unwrap();
        h.deallocate(hole).unwrap();
        // Free the rest: neighbours coalesce back to one arena-sized block.
        for (i, t) in blocks.iter().enumerate() {
            if i % 2 == 1 {
                h.deallocate(*t).unwrap();
            }
        }
        h.audit().unwrap();
        let whole = h
            .allocate(Layout::from_size_align(4096, 1).unwrap())
            .unwrap();
        assert_eq!(h.free_bytes().unwrap(), 0);
        h.deallocate(whole).unwrap();
    }

    #[test]
    fn free_list_exhaustion_is_reported_without_changing_state() {
        let r = Region::new(1024);
        let mut h = Heap::<2, 16>::new();
        unsafe { h.initialize(r.base(), 1024).unwrap() };
        let a = h.allocate(Layout::from_size_align(64, 1).unwrap()).unwrap();
        let b = h.allocate(Layout::from_size_align(64, 1).unwrap()).unwrap();
        let _c = h.allocate(Layout::from_size_align(64, 1).unwrap()).unwrap();
        h.deallocate(a).unwrap();
        // Free list holds the 64-byte hole at 0 and the tail at 192: both slots used.
        // A 128-byte, 256-aligned request cannot use the hole, and carving it from the
        // tail leaves a prefix (192..256) and a suffix, which needs a third slot.
        let free_before = h.free_bytes().unwrap();
        let live_before = h.live_allocations();
        assert_eq!(
            h.allocate(Layout::from_size_align(128, 256).unwrap()),
            Err(HeapError::MetadataExhausted)
        );
        assert_eq!(
            (h.free_bytes().unwrap(), h.live_allocations()),
            (free_before, live_before)
        );
        h.audit().unwrap();
        // Freeing the neighbour coalesces and makes room again.
        h.deallocate(b).unwrap();
        assert!(
            h.allocate(Layout::from_size_align(128, 256).unwrap())
                .is_ok()
        );
        h.audit().unwrap();
    }

    #[test]
    fn realloc_shrink_same_size_and_stale_token_after_move() {
        let r = Region::new(1024);
        let mut h = Heap::<16, 16>::new();
        unsafe { h.initialize(r.base(), 1024).unwrap() };
        let a = h.allocate(Layout::from_size_align(64, 8).unwrap()).unwrap();
        let p = h.allocation_pointer(a).unwrap();
        for i in 0..64 {
            unsafe { p.as_ptr().add(i).write(i as u8) };
        }
        let shrunk = h
            .reallocate(a, Layout::from_size_align(16, 8).unwrap())
            .unwrap();
        assert_eq!(shrunk.requested_size(), 16);
        assert_ne!(shrunk.generation(), a.generation());
        let q = h.allocation_pointer(shrunk).unwrap();
        for i in 0..16 {
            assert_eq!(
                unsafe { q.as_ptr().add(i).read() },
                i as u8,
                "prefix preserved"
            );
        }
        // The pre-realloc token is dead and cannot free or resolve anything.
        assert_eq!(h.allocation_pointer(a), Err(HeapError::InvalidAllocation));
        assert_eq!(h.deallocate(a), Err(HeapError::InvalidAllocation));
        let same = h
            .reallocate(shrunk, Layout::from_size_align(16, 8).unwrap())
            .unwrap();
        assert_eq!(h.deallocate(shrunk), Err(HeapError::InvalidAllocation));
        h.audit().unwrap();
        assert_eq!(h.live_allocations(), 1);
        h.deallocate(same).unwrap();
        assert_eq!(h.free_bytes().unwrap(), 1024);
    }

    #[test]
    fn failed_grow_keeps_old_data_and_token() {
        let r = Region::new(256);
        let mut h = Heap::<8, 8>::new();
        unsafe { h.initialize(r.base(), 256).unwrap() };
        let a = h
            .allocate(Layout::from_size_align(128, 8).unwrap())
            .unwrap();
        let _b = h
            .allocate(Layout::from_size_align(100, 8).unwrap())
            .unwrap();
        unsafe { core::ptr::write_bytes(h.allocation_pointer(a).unwrap().as_ptr(), 0x77, 128) };
        assert_eq!(
            h.reallocate(a, Layout::from_size_align(200, 8).unwrap()),
            Err(HeapError::OutOfMemory)
        );
        let p = h.allocation_pointer(a).unwrap();
        for i in 0..128 {
            assert_eq!(unsafe { p.as_ptr().add(i).read() }, 0x77);
        }
        h.audit().unwrap();
    }

    #[test]
    fn corrupted_metadata_is_detected_and_refuses_service() {
        let r = Region::new(256);
        let mut h = Heap::<8, 8>::new();
        unsafe { h.initialize(r.base(), 256).unwrap() };
        let a = h.allocate(Layout::from_size_align(32, 8).unwrap()).unwrap();
        // Overlap a free block with the live allocation.
        h.free[0] = Some(Block {
            offset: 0,
            len: 256,
        });
        assert_eq!(h.audit(), Err(HeapError::Corrupt));
        assert_eq!(
            h.allocate(Layout::from_size_align(8, 8).unwrap()),
            Err(HeapError::Corrupt)
        );
        assert_eq!(h.deallocate(a), Err(HeapError::Corrupt));
    }
}

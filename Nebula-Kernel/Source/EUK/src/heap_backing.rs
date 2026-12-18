//! Transactional Mission D physical-frame to permanent direct-map heap backing.
//! Temporary mappings are intentionally unsupported until the VM subsystem
//! provides mapping handles and a tested unmap/rollback contract.
use crate::frame_alloc::{FrameAllocator, FrameError, FrameToken};
use crate::heap::{Heap, HeapError};
use core::ptr::NonNull;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackingError {
    InvalidPageCount,
    Overflow,
    Frame(FrameError),
    MappingUnavailable,
    Heap(HeapError),
    AlreadyReleased,
    ReleaseRollbackFailed,
    RollbackFailed(FrameToken),
}
/// # Safety: implementations must return a valid, writable, exclusive virtual
/// mapping of the exact physical interval. The mapping must be a permanent
/// direct-map alias that remains valid after the frame token is released; this
/// trait does not support temporary mappings or per-region unmapping.
pub unsafe trait PhysicalMapper {
    /// # Safety: the implementor must uphold the trait's mapping contract.
    /// On `Err`, it must leave no partially installed mapping behind.
    unsafe fn map(
        &mut self,
        physical_start: u64,
        bytes: usize,
    ) -> Result<NonNull<u8>, BackingError>;
}
pub struct IdentityMapper {
    limit: u64,
}
impl IdentityMapper {
    /// # Safety: active page tables must identity-map writable memory in [0,limit).
    pub const unsafe fn new(limit: u64) -> Self {
        Self { limit }
    }
}
unsafe impl PhysicalMapper for IdentityMapper {
    unsafe fn map(&mut self, start: u64, bytes: usize) -> Result<NonNull<u8>, BackingError> {
        let len = u64::try_from(bytes).map_err(|_| BackingError::Overflow)?;
        let end = start.checked_add(len).ok_or(BackingError::Overflow)?;
        if start < 4096 || end > self.limit || bytes == 0 {
            return Err(BackingError::MappingUnavailable);
        }
        let addr = usize::try_from(start).map_err(|_| BackingError::Overflow)?;
        NonNull::new(addr as *mut u8).ok_or(BackingError::MappingUnavailable)
    }
}
#[must_use = "retain this ownership record while the heap uses the backing frames"]
pub struct BackingRegion {
    token: FrameToken,
    base: NonNull<u8>,
    bytes: usize,
    released: bool,
}
impl BackingRegion {
    pub const fn base(&self) -> NonNull<u8> {
        self.base
    }
    pub const fn bytes(&self) -> usize {
        self.bytes
    }
    pub const fn physical_start(&self) -> u64 {
        self.token.start
    }
    pub const fn pages(&self) -> u64 {
        self.token.pages
    }
    pub const fn is_released(&self) -> bool {
        self.released
    }
    /// Roll back before a Heap has accepted this region.
    /// # Safety
    /// The region must not have been passed to Heap::initialize or otherwise dereferenced.
    pub unsafe fn release_uninitialized<const R: usize, const N: usize>(
        &mut self,
        allocator: &mut FrameAllocator<R, N>,
    ) -> Result<(), BackingError> {
        if self.released {
            return Err(BackingError::AlreadyReleased);
        }
        allocator.release(self.token).map_err(BackingError::Frame)?;
        self.released = true;
        Ok(())
    }
    pub fn release<const F: usize, const A: usize, const R: usize, const N: usize>(
        &mut self,
        allocator: &mut FrameAllocator<R, N>,
        heap: &mut Heap<F, A>,
    ) -> Result<(), BackingError> {
        if self.released {
            return Err(BackingError::AlreadyReleased);
        }
        if !heap.owns_backing(self.base, self.bytes) {
            return Err(BackingError::Heap(HeapError::InvalidRegion));
        }
        heap.shutdown().map_err(BackingError::Heap)?;
        if let Err(e) = allocator.release(self.token) {
            // SAFETY: release failed transactionally, so this object still owns
            // the same mapping and can restore the empty heap over it.
            if unsafe { heap.initialize(self.base, self.bytes) }.is_err() {
                return Err(BackingError::ReleaseRollbackFailed);
            }
            return Err(BackingError::Frame(e));
        }
        self.released = true;
        Ok(())
    }
}
pub fn acquire<const R: usize, const N: usize, M: PhysicalMapper>(
    allocator: &mut FrameAllocator<R, N>,
    pages: u64,
    mapper: &mut M,
) -> Result<BackingRegion, BackingError> {
    if pages == 0 {
        return Err(BackingError::InvalidPageCount);
    }
    let bytes64 = pages.checked_mul(4096).ok_or(BackingError::Overflow)?;
    let bytes = usize::try_from(bytes64).map_err(|_| BackingError::Overflow)?;
    let token = allocator.allocate(pages).map_err(BackingError::Frame)?;
    // SAFETY: mapper implementors are required to uphold PhysicalMapper.
    let base = match unsafe { mapper.map(token.start, bytes) } {
        Ok(p) => p,
        Err(e) => {
            return match allocator.release(token) {
                Ok(()) => Err(e),
                Err(_) => Err(BackingError::RollbackFailed(token)),
            };
        }
    };
    let virtual_start = base.as_ptr() as usize;
    if virtual_start % 4096 != 0 || virtual_start.checked_add(bytes).is_none() {
        return match allocator.release(token) {
            Ok(()) => Err(BackingError::MappingUnavailable),
            Err(_) => Err(BackingError::RollbackFailed(token)),
        };
    }
    Ok(BackingRegion {
        token,
        base,
        bytes,
        released: false,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame_alloc::FrameRange;
    use crate::heap::Heap;
    use core::alloc::Layout;
    use std::alloc::{alloc, dealloc};
    struct Region(*mut u8, Layout);
    impl Region {
        fn new(n: usize) -> Self {
            let l = Layout::from_size_align(n, 4096).unwrap();
            let p = unsafe { alloc(l) };
            assert!(!p.is_null());
            Self(p, l)
        }
    }
    impl Drop for Region {
        fn drop(&mut self) {
            unsafe { dealloc(self.0, self.1) }
        }
    }
    struct Mapper {
        ptr: NonNull<u8>,
        len: usize,
        fail: bool,
    }
    unsafe impl PhysicalMapper for Mapper {
        unsafe fn map(&mut self, _: u64, n: usize) -> Result<NonNull<u8>, BackingError> {
            if self.fail || n > self.len {
                Err(BackingError::MappingUnavailable)
            } else {
                Ok(self.ptr)
            }
        }
    }
    #[test]
    fn acquire_heap_and_release_after_empty() {
        let mem = Region::new(8192);
        let mut a = FrameAllocator::<4, 4>::new();
        a.add_range(FrameRange::new(0x20000, 8).unwrap()).unwrap();
        let mut m = Mapper {
            ptr: NonNull::new(mem.0).unwrap(),
            len: 8192,
            fail: false,
        };
        let mut b = acquire(&mut a, 2, &mut m).unwrap();
        let wrong_memory = Region::new(8192);
        let mut wrong_heap = Heap::<8, 8>::new();
        unsafe {
            wrong_heap
                .initialize(NonNull::new(wrong_memory.0).unwrap(), 8192)
                .unwrap()
        };
        assert_eq!(
            b.release(&mut a, &mut wrong_heap),
            Err(BackingError::Heap(HeapError::InvalidRegion))
        );
        assert_eq!(a.allocated_pages(), 2);
        wrong_heap.shutdown().unwrap();
        let mut h = Heap::<8, 8>::new();
        unsafe { h.initialize(b.base(), b.bytes()).unwrap() };
        let t = h
            .allocate(Layout::from_size_align(64, 16).unwrap())
            .unwrap();
        assert_eq!(
            b.release(&mut a, &mut h),
            Err(BackingError::Heap(HeapError::LiveAllocations))
        );
        h.deallocate(t).unwrap();
        b.release(&mut a, &mut h).unwrap();
        assert_eq!(a.allocated_pages(), 0);
        a.audit().unwrap();
    }
    #[test]
    fn mapping_failure_rolls_back_frames() {
        let mem = Region::new(4096);
        let mut a = FrameAllocator::<2, 2>::new();
        a.add_range(FrameRange::new(0x30000, 4).unwrap()).unwrap();
        let mut m = Mapper {
            ptr: NonNull::new(mem.0).unwrap(),
            len: 4096,
            fail: true,
        };
        assert_eq!(
            acquire(&mut a, 1, &mut m).err(),
            Some(BackingError::MappingUnavailable)
        );
        assert_eq!(a.allocated_pages(), 0);
        assert_eq!(a.free_pages(), 4);
        a.audit().unwrap();
    }
    #[test]
    fn failed_frame_release_restores_empty_heap_and_retains_ownership() {
        let mem = Region::new(4096);
        let mut a = FrameAllocator::<1, 4>::new();
        a.add_range(FrameRange::new(0x60000, 4).unwrap()).unwrap();
        let first = a.allocate(1).unwrap();
        let mut m = Mapper {
            ptr: NonNull::new(mem.0).unwrap(),
            len: 4096,
            fail: false,
        };
        let mut b = acquire(&mut a, 1, &mut m).unwrap();
        let intervening = a.allocate(1).unwrap();
        let mut h = Heap::<4, 4>::new();
        unsafe { h.initialize(b.base(), b.bytes()).unwrap() };
        assert_eq!(
            b.release(&mut a, &mut h),
            Err(BackingError::Frame(FrameError::Capacity))
        );
        assert!(!b.is_released());
        assert!(h.is_initialized());
        assert_eq!(h.free_bytes().unwrap(), 4096);
        h.audit().unwrap();
        a.release(intervening).unwrap();
        b.release(&mut a, &mut h).unwrap();
        a.release(first).unwrap();
        assert_eq!(a.allocated_pages(), 0);
        a.audit().unwrap();
    }
    #[test]
    fn invalid_mapping_alignment_rolls_back_frames() {
        let mem = Region::new(8192);
        let mut a = FrameAllocator::<2, 2>::new();
        a.add_range(FrameRange::new(0x50000, 2).unwrap()).unwrap();
        let unaligned = NonNull::new(unsafe { mem.0.add(1) }).unwrap();
        let mut m = Mapper {
            ptr: unaligned,
            len: 8192,
            fail: false,
        };
        assert_eq!(
            acquire(&mut a, 1, &mut m).err(),
            Some(BackingError::MappingUnavailable)
        );
        assert_eq!(a.allocated_pages(), 0);
        assert_eq!(a.free_pages(), 2);
        a.audit().unwrap();
    }
    #[test]
    fn invalid_and_exhausted_requests_preserve_state() {
        let mem = Region::new(4096);
        let mut a = FrameAllocator::<2, 2>::new();
        a.add_range(FrameRange::new(0x40000, 1).unwrap()).unwrap();
        let mut m = Mapper {
            ptr: NonNull::new(mem.0).unwrap(),
            len: 4096,
            fail: false,
        };
        assert_eq!(
            acquire(&mut a, 0, &mut m).err(),
            Some(BackingError::InvalidPageCount)
        );
        assert_eq!(
            acquire(&mut a, 2, &mut m).err(),
            Some(BackingError::Frame(FrameError::OutOfMemory))
        );
        assert_eq!(a.allocated_pages(), 0);
        a.audit().unwrap();
    }
    #[test]
    fn identity_mapper_enforces_bounds_overflow_and_low_page() {
        // SAFETY: the mapper is only asked to compute addresses; nothing is dereferenced.
        let mut m = unsafe { IdentityMapper::new(0x10_0000) };
        let ok = unsafe { m.map(0x2000, 4096) }.unwrap();
        assert_eq!(ok.as_ptr() as usize, 0x2000);
        assert_eq!(
            unsafe { m.map(0x0, 4096) },
            Err(BackingError::MappingUnavailable)
        );
        assert_eq!(
            unsafe { m.map(0x2000, 0) },
            Err(BackingError::MappingUnavailable)
        );
        assert_eq!(
            unsafe { m.map(0xF_F000, 8192) },
            Err(BackingError::MappingUnavailable)
        );
        assert!(unsafe { m.map(0xF_F000, 4096) }.is_ok());
        assert_eq!(
            unsafe { m.map(u64::MAX - 10, 4096) },
            Err(BackingError::Overflow)
        );
    }
    #[test]
    fn release_uninitialized_returns_frames_once() {
        let mem = Region::new(4096);
        let mut a = FrameAllocator::<2, 2>::new();
        a.add_range(FrameRange::new(0x70000, 2).unwrap()).unwrap();
        let mut m = Mapper {
            ptr: NonNull::new(mem.0).unwrap(),
            len: 4096,
            fail: false,
        };
        let mut b = acquire(&mut a, 1, &mut m).unwrap();
        assert_eq!(b.physical_start(), 0x70000);
        assert_eq!(b.pages(), 1);
        assert_eq!(a.allocated_pages(), 1);
        // SAFETY: the region was never given to a Heap or dereferenced.
        unsafe { b.release_uninitialized(&mut a).unwrap() };
        assert!(b.is_released());
        assert_eq!(a.allocated_pages(), 0);
        assert_eq!(
            unsafe { b.release_uninitialized(&mut a) },
            Err(BackingError::AlreadyReleased)
        );
        let mut h = Heap::<4, 4>::new();
        assert_eq!(
            b.release(&mut a, &mut h),
            Err(BackingError::AlreadyReleased)
        );
        assert_eq!(a.allocated_pages(), 0);
        a.audit().unwrap();
    }
    #[test]
    fn double_release_after_heap_release_is_rejected() {
        let mem = Region::new(4096);
        let mut a = FrameAllocator::<2, 2>::new();
        a.add_range(FrameRange::new(0x80000, 2).unwrap()).unwrap();
        let mut m = Mapper {
            ptr: NonNull::new(mem.0).unwrap(),
            len: 4096,
            fail: false,
        };
        let mut b = acquire(&mut a, 1, &mut m).unwrap();
        let mut h = Heap::<4, 4>::new();
        unsafe { h.initialize(b.base(), b.bytes()).unwrap() };
        b.release(&mut a, &mut h).unwrap();
        assert!(!h.is_initialized());
        assert_eq!(
            b.release(&mut a, &mut h),
            Err(BackingError::AlreadyReleased)
        );
        assert_eq!(a.allocated_pages(), 0);
        a.audit().unwrap();
    }
    #[test]
    fn page_count_overflow_is_reported_before_allocating() {
        let mem = Region::new(4096);
        let mut a = FrameAllocator::<2, 2>::new();
        a.add_range(FrameRange::new(0x90000, 2).unwrap()).unwrap();
        let mut m = Mapper {
            ptr: NonNull::new(mem.0).unwrap(),
            len: 4096,
            fail: false,
        };
        assert_eq!(
            acquire(&mut a, u64::MAX, &mut m).err(),
            Some(BackingError::Overflow)
        );
        assert_eq!(a.allocated_pages(), 0);
        a.audit().unwrap();
    }
    #[test]
    fn rollback_failure_reports_the_retained_token() {
        // Mapping fails after allocation; the rollback release is made to fail by
        // having the mapper consume the only free-list slot via a competing allocation.
        struct Hostile<'a, const R: usize, const N: usize> {
            alloc: *mut FrameAllocator<R, N>,
            _p: core::marker::PhantomData<&'a ()>,
            held: Option<FrameToken>,
        }
        unsafe impl<const R: usize, const N: usize> PhysicalMapper for Hostile<'_, R, N> {
            unsafe fn map(&mut self, _: u64, _: usize) -> Result<NonNull<u8>, BackingError> {
                // SAFETY: test-only; acquire() holds no other live borrow while map runs
                // and does not touch the allocator until map returns.
                let a = unsafe { &mut *self.alloc };
                self.held = a.allocate(1).ok();
                Err(BackingError::MappingUnavailable)
            }
        }
        let mut a = FrameAllocator::<1, 4>::new();
        a.add_range(FrameRange::new(0xA0000, 4).unwrap()).unwrap();
        let first = a.allocate(1).unwrap();
        let p: *mut FrameAllocator<1, 4> = &mut a;
        let mut m = Hostile {
            alloc: p,
            _p: core::marker::PhantomData,
            held: None,
        };
        let r = acquire(unsafe { &mut *p }, 1, &mut m).err();
        // Free list capacity is 1: with the competing frame held, returning the
        // acquired frame would need a second extent, so the rollback must fail and
        // the token must be handed back to the caller rather than dropped.
        let token = match r {
            Some(BackingError::RollbackFailed(t)) => t,
            other => panic!("expected RollbackFailed, got {other:?}"),
        };
        assert_eq!(token.pages, 1);
        assert_eq!(a.allocated_pages(), 3);
        a.release(m.held.take().unwrap()).unwrap();
        a.release(token).unwrap();
        a.release(first).unwrap();
        assert_eq!(a.allocated_pages(), 0);
        a.audit().unwrap();
    }
}

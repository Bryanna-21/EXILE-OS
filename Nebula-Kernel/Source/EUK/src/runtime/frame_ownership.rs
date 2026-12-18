//! Process-scoped H2 frame ownership for E3/E4 address spaces.
//!
//! This adapter never allocates physical memory directly. H1 remains the sole
//! allocator; every frame is represented by an H2 handle held by H2FrameSource.
use crate::{
    e3::vm::frame_source::{FrameLease, FrameSource, FrameSourceError},
    h2::{FrameOwner, H2Memory},
};

pub struct ProcessFrameSource<
    'm,
    'a,
    const R: usize,
    const A: usize,
    const N: usize,
    const SLOTS: usize,
> {
    process_id: u64,
    inner: crate::e3::vm::h2_frame_source::H2FrameSource<'m, 'a, R, A, N, SLOTS>,
}

impl<'m, 'a, const R: usize, const A: usize, const N: usize, const SLOTS: usize>
    ProcessFrameSource<'m, 'a, R, A, N, SLOTS>
{
    pub fn new(memory: &'m mut H2Memory<'a, R, A, N>, process_id: u64) -> Self {
        Self {
            process_id,
            inner: crate::e3::vm::h2_frame_source::H2FrameSource::new(
                memory,
                FrameOwner::Process(process_id),
            ),
        }
    }

    pub const fn process_id(&self) -> u64 {
        self.process_id
    }

    pub fn live(&self) -> usize {
        self.inner.live()
    }

    /// Confirms that this source still represents the expected process and that
    /// the underlying H2 manager passes its complete ownership audit.
    pub fn audit(&self, expected_process: u64) -> Result<(), ProcessFrameError> {
        if self.process_id != expected_process
            || self.inner.owner() != FrameOwner::Process(expected_process)
        {
            return Err(ProcessFrameError::OwnerMismatch);
        }
        self.inner.memory().audit().map_err(ProcessFrameError::H2)
    }
}

impl<const R: usize, const A: usize, const N: usize, const SLOTS: usize> FrameSource
    for ProcessFrameSource<'_, '_, R, A, N, SLOTS>
{
    fn allocate(&mut self) -> Result<FrameLease, FrameSourceError> {
        self.inner.allocate()
    }

    fn validate(&self, lease: FrameLease) -> bool {
        self.inner.validate(lease)
    }

    fn release(&mut self, lease: FrameLease) -> Result<(), FrameSourceError> {
        self.inner.release(lease)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessFrameError {
    OwnerMismatch,
    H2(crate::h2::H2Error),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame_alloc::{FrameAllocator, FrameRange};

    fn allocator() -> FrameAllocator<8, 32> {
        let mut allocator = FrameAllocator::new();
        allocator
            .add_range(FrameRange::new(0x20_0000, 16).unwrap())
            .unwrap();
        allocator
    }

    #[test]
    fn process_frames_are_owned_by_the_requested_process_and_released_once() {
        let mut allocator = allocator();
        let before = allocator.free_pages();
        let mut memory = H2Memory::<8, 32, 16>::new(&mut allocator);
        {
            let mut frames = ProcessFrameSource::<8, 32, 16, 16>::new(&mut memory, 41);
            let lease = frames.allocate().unwrap();
            assert!(frames.validate(lease));
            assert_eq!(frames.live(), 1);
            frames.audit(41).unwrap();
            assert_eq!(frames.audit(42), Err(ProcessFrameError::OwnerMismatch));
            frames.release(lease).unwrap();
            assert!(!frames.validate(lease));
            assert_eq!(frames.live(), 0);
            frames.audit(41).unwrap();
        }
        memory.shutdown().unwrap();
        assert_eq!(allocator.free_pages(), before);
    }

    #[test]
    fn process_frame_source_rejects_stale_release() {
        let mut allocator = allocator();
        let mut memory = H2Memory::<8, 32, 16>::new(&mut allocator);
        {
            let mut frames = ProcessFrameSource::<8, 32, 16, 8>::new(&mut memory, 7);
            let lease = frames.allocate().unwrap();
            frames.release(lease).unwrap();
            assert_eq!(frames.release(lease), Err(FrameSourceError::Stale));
        }
        memory.shutdown().unwrap();
    }
}

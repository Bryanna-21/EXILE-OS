//! Zeroing of data frames before they become visible to a mapping (F4).
//!
//! F3 scrubs *table* frames when it releases them. Data frames handed out for
//! anonymous regions are different: they carry whatever the previous owner left, so
//! they must be zeroed before a user mapping can reach them. The address space calls
//! the scrubber on every anonymous frame before mapping it and fails closed if the
//! scrub fails. There is deliberately no "no-op scrubber" in this crate.
use crate::e3::vm::{
    frame_source::FrameLease,
    mission_f::mapped_window::MappedPhysicalWindow,
};
use core::sync::atomic::{Ordering, compiler_fence};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrubError;

pub trait FrameScrubber {
    /// Zeroes the 4 KiB frame identified by a currently live ownership lease.
    /// On `Ok`, every byte is zero.
    fn scrub(&mut self, lease: FrameLease) -> Result<(), ScrubError>;
}

/// Scrubs frames through a checked physical window (the same mechanism as F3's
/// `MappedWindowBackend`).
pub struct WindowScrubber {
    window: MappedPhysicalWindow,
}

impl WindowScrubber {
    /// Creates a scrubber over a permanently mapped physical window.
    ///
    /// # Safety
    /// The caller must ensure that every frame passed to this scrubber is
    /// exclusively accessible for the entire scrub operation. This includes
    /// preventing concurrent access through other direct-map aliases, kernel
    /// mappings, user mappings, references, or other CPUs. The caller must
    /// also synchronize all CPUs that could access those aliases.
    pub const unsafe fn new(window: MappedPhysicalWindow) -> Self {
        Self { window }
    }
}

impl FrameScrubber for WindowScrubber {
    fn scrub(&mut self, lease: FrameLease) -> Result<(), ScrubError> {
        let page = self
            .window
            .translate_page(lease.physical())
            .map_err(|_| ScrubError)?;
        let words = page.as_ptr().cast::<u64>();
        for i in 0..512 {
            // SAFETY: `translate_page` proves the page lies inside the mapped,
            // writable window and that its address is aligned. The unsafe
            // constructor contract requires the caller to guarantee exclusive
            // access to this frame throughout this operation.
            unsafe { words.add(i).write_volatile(0) };
        }
        compiler_fence(Ordering::SeqCst);
        Ok(())
    }
}

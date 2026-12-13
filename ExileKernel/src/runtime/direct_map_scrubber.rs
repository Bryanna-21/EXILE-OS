//! Frame scrubbing through the verified U2 direct map.
//!
//! This is the production data-frame scrubber for E4. It accepts only a live
//! ownership lease and translates the complete page through U2's verified usable-RAM
//! coverage; it never treats a physical address as a pointer directly.
use crate::{
    e3::vm::frame_source::FrameLease,
    e4::scrub::{FrameScrubber, ScrubError},
    u2::boot_adapter::VerifiedDirectMap,
};
use core::sync::atomic::{compiler_fence, Ordering};

const PAGE_BYTES: u64 = 4096;
const WORDS_PER_PAGE: usize = 512;

pub struct U2DirectMapScrubber {
    direct_map: VerifiedDirectMap,
}

impl U2DirectMapScrubber {
    /// Creates a scrubber backed by the direct map proven by U2.
    ///
    /// # Safety
    /// Each lease passed to scrub must remain exclusively owned by its caller for
    /// the entire operation. No other CPU or subsystem may access the frame through
    /// a direct-map or other virtual alias until scrubbing has completed.
    pub unsafe fn new(direct_map: VerifiedDirectMap) -> Self {
        Self { direct_map }
    }
}

impl FrameScrubber for U2DirectMapScrubber {
    fn scrub(&mut self, lease: FrameLease) -> Result<(), ScrubError> {
        let physical = lease.physical();
        if physical & (PAGE_BYTES - 1) != 0 {
            return Err(ScrubError);
        }
        let virtual_address = self
            .direct_map
            .phys_to_virt(physical, PAGE_BYTES)
            .map_err(|_| ScrubError)?;
        if virtual_address & (PAGE_BYTES - 1) != 0 {
            return Err(ScrubError);
        }
        let address = usize::try_from(virtual_address).map_err(|_| ScrubError)?;
        let words = address as *mut u64;
        for index in 0..WORDS_PER_PAGE {
            // SAFETY: U2 proved the full page is mapped writable usable RAM; the
            // FrameLease and constructor contracts guarantee exclusive ownership.
            unsafe { core::ptr::write_volatile(words.add(index), 0) };
        }
        compiler_fence(Ordering::SeqCst);
        Ok(())
    }
}

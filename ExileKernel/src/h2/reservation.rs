//! H1 handoff reservation contract checks; reserved pages remain outside H2 ownership.
use crate::frame_alloc::FrameStats;
use super::error::H2Error;
pub fn validate_handoff(stats: FrameStats) -> Result<(), H2Error> {
    if stats.available_frames.checked_add(stats.allocated_frames) != Some(stats.eligible_frames)
        || stats.reserved_frames.checked_add(stats.unusable_frames).is_none() {
        return Err(H2Error::InvariantViolation);
    }
    Ok(())
}

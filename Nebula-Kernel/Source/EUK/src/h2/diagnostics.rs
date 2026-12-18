//! Allocation-free diagnostic formatting for serial/debug sinks.
use core::fmt::{self, Write};
use super::stats::H2Stats;
pub fn write_stats(out: &mut impl Write, s: H2Stats) -> fmt::Result {
    write!(out, "H2 frames eligible={} allocated={} free={} reserved={} unusable={} attempts={} failed={} live={} leases={} shared={} pinned={} pending_release={}",
        s.frames.eligible_frames, s.frames.allocated_frames, s.frames.available_frames,
        s.frames.reserved_frames, s.frames.unusable_frames, s.frames.allocation_attempts,
        s.frames.failed_allocations, s.ownership.live_allocations, s.ownership.live_leases,
        s.ownership.shared_allocations, s.ownership.pinned_allocations,
        s.ownership.pending_release_allocations)
}

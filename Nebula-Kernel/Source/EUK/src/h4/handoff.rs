pub use crate::e3::vm::h2_frame_source::H2FrameHandoff;

/// A handoff is non-cloneable and owns the source's original exclusive H2Memory borrow.
/// Moving it into H4 is the only supported way to begin H3 registration.
pub fn handoff_count<const R: usize, const A: usize, const N: usize, const S: usize>(
    handoff: &H2FrameHandoff<'_, '_, R, A, N, S>,
) -> usize {
    handoff.len()
}

use super::{
    error::H4Error,
    teardown::{H4BuildFailure, H4Session},
    validation,
};
use crate::{
    e3::vm::h2_frame_source::H2FrameHandoff,
    h2::H2FrameHandle,
    h3::{H3Config, Reclaimer},
};

pub fn begin<'m, 'a, const R: usize, const A: usize, const N: usize, const S: usize>(
    handoff: H2FrameHandoff<'m, 'a, R, A, N, S>,
    config: H3Config,
) -> Result<H4Session<'m, 'a, R, A, N, S>, H4BuildFailure<H2FrameHandoff<'m, 'a, R, A, N, S>>> {
    let (memory, owner, handles, source_generations, len) = handoff.into_parts();
    if validation::validate_batch(&*memory, &handles, len, owner).is_err() {
        return Err(H4BuildFailure {
            error: H4Error::HandoffValidation,
            handoff: H2FrameHandoff::from_parts(memory, owner, handles, source_generations, len),
        });
    }
    let reclaimer = match Reclaimer::try_new(&mut *memory, config) {
        Ok(value) => value,
        Err((error, memory)) => {
            return Err(H4BuildFailure {
                error: H4Error::H3(error),
                handoff: H2FrameHandoff::from_parts(
                    memory,
                    owner,
                    handles,
                    source_generations,
                    len,
                ),
            });
        }
    };
    Ok(H4Session::from_parts(
        reclaimer,
        owner,
        handles,
        source_generations,
        len,
    ))
}

/// This signature intentionally accepts genuine H2 handles only; raw addresses are
/// not accepted anywhere in the H4-to-H3 adapter.
pub fn genuine_handle_count<const S: usize>(handles: &[Option<H2FrameHandle>; S]) -> usize {
    handles.iter().filter(|h| h.is_some()).count()
}

impl<'m, 'a, const R: usize, const A: usize, const N: usize, const S: usize>
    H4Session<'m, 'a, R, A, N, S>
{
    pub fn from_handoff(
        handoff: H2FrameHandoff<'m, 'a, R, A, N, S>,
        config: H3Config,
    ) -> Result<Self, H4BuildFailure<H2FrameHandoff<'m, 'a, R, A, N, S>>> {
        begin(handoff, config)
    }
}

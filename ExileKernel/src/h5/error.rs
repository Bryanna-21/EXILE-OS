use crate::h3::H3Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum H5Error {
    InvalidConfiguration,
    SampleFromFuture,
    StaleSample,
    DuplicateSample,
    SequenceRegression,
    ClockRegression,
    WorkerState,
    Reclaimer(H3Error),
    AuditFailure,
}
impl From<H3Error> for H5Error {
    fn from(value: H3Error) -> Self {
        Self::Reclaimer(value)
    }
}

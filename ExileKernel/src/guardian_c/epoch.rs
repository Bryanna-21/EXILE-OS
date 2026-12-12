use crate::guardian_b::ids::Generation;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolicyEpoch(pub Generation);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestEpoch(pub u64);

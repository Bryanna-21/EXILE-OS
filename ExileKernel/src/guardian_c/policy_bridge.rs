use crate::guardian_b::{Decision, DenialReason};
use super::error::Error;
pub fn denial(decision: Decision) -> core::result::Result<u32, Error> {
    match decision { Decision::Allow(rule) => Ok(rule), Decision::Deny(reason) => Err(Error::Denied(reason)) }
}
pub const fn fail_closed(reason: DenialReason) -> Decision { Decision::Deny(reason) }

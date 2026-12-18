//! G5 return-path adapter. D5 remains the sole architectural frame validator.
use crate::{frame::TrapFrame,usermode::UserError};
pub fn validate(frame:&TrapFrame)->Result<(),UserError>{crate::usermode::validate_return_frame(frame)}

//! Validated hand-off to D5's existing SYSRET/IRET selection.
use crate::{frame::TrapFrame,usermode::{FrameDisposition,SyscallOutcome,apply_outcome}};
use crate::g5::return_validation;
pub fn complete(frame:&mut TrapFrame,outcome:SyscallOutcome)->FrameDisposition{
 if matches!(outcome,SyscallOutcome::Exit(_)){return apply_outcome(frame,outcome)}
 if let Err(e)=return_validation::validate(frame){return FrameDisposition::Kill(e)}
 apply_outcome(frame,outcome)
}

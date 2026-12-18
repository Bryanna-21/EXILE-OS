//! Kernel stack mapping (U2): the boot stack is mapped RW+NX and the page below it is a guard.
use super::mapping_plan::{MappingPlan, Tag, PERMS_DATA};
use super::segments::KernelSegments;
use super::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackInfo {
    pub bottom: u64,
    pub top: u64,
    pub guard_start: u64,
}

impl StackInfo {
    /// A live stack pointer is valid when it lies in `(bottom, top]` (a full stack points at
    /// `top`; one byte past `bottom` is the lowest usable position for a non-empty frame).
    pub fn contains_rsp(&self, rsp: u64) -> bool {
        rsp > self.bottom && rsp <= self.top
    }
}

/// Registers the guard span first, then maps the stack; either failing leaves the plan with at
/// most the guard (the plan is discarded on error by the caller).
pub fn plan_stack<const N: usize>(plan: &mut MappingPlan<N>, seg: &KernelSegments) -> Result<StackInfo, Error> {
    plan.add_guard(seg.guard)?;
    let phys = seg.phys_of(seg.stack.start().get())?;
    plan.add(seg.stack.start().get(), seg.stack.len(), phys, PERMS_DATA, Tag::Stack)?;
    Ok(StackInfo {
        bottom: seg.stack.start().get(),
        top: seg.stack.end().get(),
        guard_start: seg.guard.start().get(),
    })
}

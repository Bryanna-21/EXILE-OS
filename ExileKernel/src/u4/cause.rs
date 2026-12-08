//! Fault cause classification (pure). Combines the decoded error code, the faulting address and
//! the stack pointer with the region map. Never guesses: anything it cannot prove is reported as
//! a weaker, explicitly named cause.
use super::pf_error::{Access, PfError};
use super::region::{Region, RegionMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    NullDereference(Access),
    /// A kernel-half fault whose address is in the (empty) low half.
    UserAddressFromKernel(Access),
    NonCanonicalAddress,
    /// Write to a present read-only kernel page (text or rodata).
    WriteToReadOnly(Region),
    /// Instruction fetch from a present non-executable page.
    ExecuteNonExecutable(Region),
    /// Access inside a guard page with RSP at the guard: the stack grew into it.
    StackOverflow { boot: bool, slot: Option<usize> },
    /// Access inside a guard page while RSP is elsewhere: a wild pointer, not an overflow.
    GuardPageAccess { boot: bool, slot: Option<usize> },
    ReservedBitViolation,
    ProtectionViolation(Region, Access),
    NotPresent(Region, Access),
    /// #DF that cannot be tied to a guard hit.
    DoubleFault,
    GeneralProtection,
    /// Any other vector: reported, not interpreted.
    Other,
}

impl Cause {
    pub const fn name(self) -> &'static str {
        match self {
            Cause::NullDereference(_) => "null-dereference",
            Cause::UserAddressFromKernel(_) => "user-address-from-kernel",
            Cause::NonCanonicalAddress => "non-canonical-address",
            Cause::WriteToReadOnly(Region::Text) => "write-to-text",
            Cause::WriteToReadOnly(_) => "write-to-read-only",
            Cause::ExecuteNonExecutable(_) => "execute-non-executable",
            Cause::StackOverflow { .. } => "stack-overflow",
            Cause::GuardPageAccess { .. } => "guard-page-access",
            Cause::ReservedBitViolation => "reserved-bit-violation",
            Cause::ProtectionViolation(..) => "protection-violation",
            Cause::NotPresent(..) => "not-present",
            Cause::DoubleFault => "double-fault",
            Cause::GeneralProtection => "general-protection",
            Cause::Other => "other",
        }
    }

    pub const fn is_stack_overflow(self) -> bool {
        matches!(self, Cause::StackOverflow { .. })
    }
}

fn guard_info(region: Region) -> Option<(bool, Option<usize>)> {
    match region {
        Region::BootGuard => Some((true, None)),
        Region::StackGuard { slot } => Some((false, Some(slot))),
        _ => None,
    }
}

/// True if `rsp` lies in `[start, end]` of the guard page (end inclusive: a push at the lowest
/// mapped stack byte leaves RSP exactly at the guard's end).
fn rsp_at_guard(map: &RegionMap, region: Region, rsp: u64) -> bool {
    map.guard_range(region).is_some_and(|(s, e)| rsp >= s && rsp <= e)
}

pub fn classify_page_fault(map: &RegionMap, err: PfError, cr2: u64, rsp: u64) -> Cause {
    if err.reserved {
        return Cause::ReservedBitViolation;
    }
    let access = err.access();
    let region = map.classify(cr2);
    if let Some((boot, slot)) = guard_info(region) {
        return if rsp_at_guard(map, region, rsp) {
            Cause::StackOverflow { boot, slot }
        } else {
            Cause::GuardPageAccess { boot, slot }
        };
    }
    match region {
        Region::Null => Cause::NullDereference(access),
        Region::User => Cause::UserAddressFromKernel(access),
        Region::NonCanonical => Cause::NonCanonicalAddress,
        _ if !err.present => Cause::NotPresent(region, access),
        Region::Text | Region::Rodata if access == Access::Write => Cause::WriteToReadOnly(region),
        _ if access == Access::Fetch => Cause::ExecuteNonExecutable(region),
        _ => Cause::ProtectionViolation(region, access),
    }
}

/// A #DF caused by a stack overflow: delivering the #PF onto the exhausted stack faulted again.
/// CR2 still holds the first fault's address, so both CR2 and RSP must point at the same guard.
pub fn classify_double_fault(map: &RegionMap, cr2: u64, rsp: u64) -> Cause {
    let region = map.classify(cr2);
    match guard_info(region) {
        Some((boot, slot)) if rsp_at_guard(map, region, rsp) => Cause::StackOverflow { boot, slot },
        _ => Cause::DoubleFault,
    }
}

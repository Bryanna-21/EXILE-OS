//! Page-fault classification and handling (F4).
//!
//! `classify` is a pure function of the validated fault, the region map and the page
//! table's current protection for the faulting page. `AddressSpace::handle_fault`
//! acts on its answer. Only two outcomes are non-fatal, and both require the tables
//! and regions to agree that the access is legitimate:
//!   * a first touch of a demand-backed page (a fresh zeroed frame is mapped), and
//!   * a stale translation (the tables already allow the access, so the local TLB
//!     entry is dropped and the instruction retried; a second identical fault in a
//!     row is treated as fatal so a broken invalidation cannot loop forever).
//! Everything else is a [`FatalFault`]; nothing fatal is ever turned into success.
use super::{
    E4Error,
    address_space::AddressSpace,
    canonical::{Half, half_of},
    fault_context::{FaultContext, FaultContextError, ValidFault},
    guard::{self, GuardHit},
    permissions::{Access, Protection},
    region::{Backing, RegionId},
    region_tree::RegionMap,
    scrub::FrameScrubber,
    table_allocator,
};
use crate::e3::vm::{
    backend::PageTableMemory,
    fault::{self as hw, FaultClass, FaultInfo},
    frame_source::FrameSource,
    tlb::TlbInvalidator,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FatalReason {
    BadContext(FaultContextError),
    SpaceNotLive,
    /// User-mode code touched a kernel-half address.
    KernelAddressFromUser,
    HardwareReservedBit,
    HardwareProtectionKey,
    HardwareShadowStack,
    /// The address is in no region.
    NoRegion,
    /// The address is in a guard region.
    GuardPage(GuardHit),
    /// The region does not permit this access.
    ProtectionViolation(Access),
    /// The region permits it but the page tables are stricter: metadata and tables
    /// disagree.
    TableMismatch,
    /// A populated (non-demand) region is missing a page.
    MissingBackedPage,
    /// The same stale-translation fault repeated right after its invalidation.
    StaleTranslationPersists,
    DemandFailed(E4Error),
    InvalidationFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FatalFault {
    pub reason: FatalReason,
    pub address: u64,
    pub access: Option<Access>,
    pub instruction_pointer: u64,
    pub from_user: bool,
    pub region: Option<RegionId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultResolution {
    /// A zeroed page was mapped; retry the instruction.
    DemandFilled { page: u64 },
    /// A stale local TLB entry was dropped; retry the instruction.
    StaleTranslationFlushed { page: u64 },
}

/// The pure classification result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Fatal(FatalReason),
    Demand { page: u64 },
    StaleTranslation { page: u64 },
}

/// Receives every fatal fault before it is returned to the caller.
pub trait FaultReporter {
    fn report(&mut self, fault: &FatalFault);
}

pub fn classify<const R: usize>(
    regions: &RegionMap<R>,
    fault: &ValidFault,
    current: Option<Protection>,
) -> Decision {
    let info = FaultInfo {
        address: fault.address,
        instruction_pointer: fault.instruction_pointer,
        bits: fault.bits,
        from_user: fault.from_user,
    };
    match hw::classify(info) {
        FaultClass::ReservedBit => return Decision::Fatal(FatalReason::HardwareReservedBit),
        FaultClass::ProtectionKey => return Decision::Fatal(FatalReason::HardwareProtectionKey),
        FaultClass::ShadowStack => return Decision::Fatal(FatalReason::HardwareShadowStack),
        FaultClass::Malformed => {
            return Decision::Fatal(FatalReason::BadContext(
                FaultContextError::PrivilegeMismatch,
            ));
        }
        _ => {}
    }
    if fault.from_user && half_of(fault.address) == Ok(Half::Kernel) {
        return Decision::Fatal(FatalReason::KernelAddressFromUser);
    }
    let Some(region) = regions.find(fault.address) else {
        return Decision::Fatal(FatalReason::NoRegion);
    };
    if region.is_guard() {
        return match guard::identify(regions, fault.address) {
            Some(hit) => Decision::Fatal(FatalReason::GuardPage(hit)),
            None => Decision::Fatal(FatalReason::NoRegion),
        };
    }
    if !region.prot.allows(fault.access) {
        return Decision::Fatal(FatalReason::ProtectionViolation(fault.access));
    }
    match (fault.bits.present, current) {
        // Hardware says present and the tables allow it: only a stale TLB entry can
        // explain the fault. Hardware says present but the tables forbid it.
        (true, Some(p)) if p.allows(fault.access) => {
            Decision::StaleTranslation { page: fault.page }
        }
        (true, _) => Decision::Fatal(FatalReason::TableMismatch),
        // Not present in hardware but present in the tables: another CPU mapped it
        // meanwhile (or a stale negative); a local flush and retry is correct.
        (false, Some(p)) if p.allows(fault.access) => {
            Decision::StaleTranslation { page: fault.page }
        }
        (false, Some(_)) => Decision::Fatal(FatalReason::TableMismatch),
        (false, None) => match region.backing {
            Backing::Demand => Decision::Demand { page: fault.page },
            _ => Decision::Fatal(FatalReason::MissingBackedPage),
        },
    }
}

impl<F, B, T, Z, const N: usize, const M: usize, const R: usize> AddressSpace<F, B, T, Z, N, M, R>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
    Z: FrameScrubber,
{
    pub fn handle_fault(&mut self, ctx: &FaultContext) -> Result<FaultResolution, FatalFault> {
        let base = |reason, access, region| FatalFault {
            reason,
            address: ctx.address,
            access,
            instruction_pointer: ctx.instruction_pointer,
            from_user: ctx.from_user,
            region,
        };
        let fault = ctx
            .validate()
            .map_err(|e| base(FatalReason::BadContext(e), None, None))?;
        let region_id = self.regions.find(fault.address).map(|r| r.id);
        let fatal = |reason| base(reason, Some(fault.access), region_id);
        if !self.lifecycle.may_map() {
            return Err(fatal(FatalReason::SpaceNotLive));
        }
        let current = self
            .vm
            .translate(fault.page)
            .ok()
            .map(|t| Protection::from_perms(t.permissions));
        match classify(&self.regions, &fault, current) {
            Decision::Fatal(reason) => {
                self.last_spurious = None;
                Err(fatal(reason))
            }
            Decision::StaleTranslation { page } => {
                if self.last_spurious == Some((page, fault.access)) {
                    self.last_spurious = None;
                    return Err(fatal(FatalReason::StaleTranslationPersists));
                }
                self.last_spurious = Some((page, fault.access));
                self.vm
                    .tlb_mut()
                    .invalidate_page(page)
                    .map_err(|_| fatal(FatalReason::InvalidationFailed))?;
                Ok(FaultResolution::StaleTranslationFlushed { page })
            }
            Decision::Demand { page } => {
                self.last_spurious = None;
                self.fill_demand(page)
                    .map_err(|e| fatal(FatalReason::DemandFailed(e)))?;
                Ok(FaultResolution::DemandFilled { page })
            }
        }
    }

    /// As [`handle_fault`](Self::handle_fault), but every fatal fault is reported first.
    pub fn handle_fault_reporting<P: FaultReporter>(
        &mut self,
        ctx: &FaultContext,
        reporter: &mut P,
    ) -> Result<FaultResolution, FatalFault> {
        self.handle_fault(ctx).inspect_err(|f| reporter.report(f))
    }

    fn fill_demand(&mut self, page: u64) -> Result<(), E4Error> {
        self.ensure_live()?;
        let region = *self
            .regions
            .find(page)
            .ok_or(E4Error::Inconsistent("demand page left its region"))?;
        let range = super::canonical::VaRange::new(page, crate::e3::vm::geometry::PAGE_SIZE)?;
        table_allocator::preflight(&self.vm, &self.quota, range)?;
        let perms = region.prot.to_perms(range.half())?;
        self.map_anonymous_page(page, perms)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        fault_context::FaultContext,
        region::{RegionKind, test_support::region},
    };
    use super::*;

    fn map() -> RegionMap<8> {
        let mut m = RegionMap::new();
        m.insert(region(
            1,
            0x1e000,
            2,
            Protection::NONE,
            RegionKind::Guard,
            Backing::None,
        ))
        .unwrap();
        m.insert(region(
            2,
            0x20000,
            4,
            Protection::RW,
            RegionKind::Stack,
            Backing::Demand,
        ))
        .unwrap();
        m.insert(region(
            3,
            0x40000,
            2,
            Protection::RX,
            RegionKind::Code,
            Backing::Anonymous,
        ))
        .unwrap();
        m.insert(region(
            4,
            0x50000,
            2,
            Protection::READ,
            RegionKind::Data,
            Backing::Anonymous,
        ))
        .unwrap();
        m
    }
    fn fault(address: u64, code: u64, user: bool) -> ValidFault {
        FaultContext {
            address,
            error_code: code,
            instruction_pointer: 0x40_0000,
            from_user: user,
            cpu: 0,
        }
        .validate()
        .unwrap()
    }

    #[test]
    fn demand_page_is_the_only_non_present_success() {
        let m = map();
        assert_eq!(
            classify(&m, &fault(0x21234, 0b110, true), None),
            Decision::Demand { page: 0x21000 }
        );
        // Anonymous region missing a page is corruption, not demand.
        assert_eq!(
            classify(&m, &fault(0x40000, 0b100, true), None),
            Decision::Fatal(FatalReason::MissingBackedPage)
        );
        assert_eq!(
            classify(&m, &fault(0x90000, 0b100, true), None),
            Decision::Fatal(FatalReason::NoRegion)
        );
    }

    #[test]
    fn guard_hits_report_stack_overflow() {
        let m = map();
        match classify(&m, &fault(0x1f800, 0b110, true), None) {
            Decision::Fatal(FatalReason::GuardPage(hit)) => {
                assert_eq!(hit.side, guard::GuardSide::BelowStack);
                assert_eq!(hit.stack.map(|i| i.get()), Some(2));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn region_protection_is_enforced_before_the_tables_are_consulted() {
        let m = map();
        let ro = Some(Protection::READ);
        // Write to read-only data, present fault.
        assert_eq!(
            classify(&m, &fault(0x50000, 0b111, true), ro),
            Decision::Fatal(FatalReason::ProtectionViolation(Access::Write))
        );
        // Fetch from non-executable stack.
        assert_eq!(
            classify(&m, &fault(0x20000, 0b10101, true), Some(Protection::RW)),
            Decision::Fatal(FatalReason::ProtectionViolation(Access::Execute))
        );
        // Write to code.
        assert_eq!(
            classify(&m, &fault(0x40000, 0b111, true), Some(Protection::RX)),
            Decision::Fatal(FatalReason::ProtectionViolation(Access::Write))
        );
    }

    #[test]
    fn stale_translation_needs_the_tables_to_allow_the_access() {
        let m = map();
        // Region allows write, tables allow write, hardware faulted: stale entry.
        assert_eq!(
            classify(&m, &fault(0x20000, 0b111, true), Some(Protection::RW)),
            Decision::StaleTranslation { page: 0x20000 }
        );
        // Region allows write but tables are read-only: disagreement, fatal.
        assert_eq!(
            classify(&m, &fault(0x20000, 0b111, true), Some(Protection::READ)),
            Decision::Fatal(FatalReason::TableMismatch)
        );
        // Present fault with no table entry at all.
        assert_eq!(
            classify(&m, &fault(0x20000, 0b111, true), None),
            Decision::Fatal(FatalReason::TableMismatch)
        );
        // Hardware says not present, tables say present and allowed: flush and retry.
        assert_eq!(
            classify(&m, &fault(0x20000, 0b110, true), Some(Protection::RW)),
            Decision::StaleTranslation { page: 0x20000 }
        );
    }

    #[test]
    fn privilege_and_hardware_class_errors_are_fatal() {
        let m = map();
        assert_eq!(
            classify(&m, &fault(0xffff_8000_0000_1000, 0b100, true), None),
            Decision::Fatal(FatalReason::KernelAddressFromUser)
        );
        assert_eq!(
            classify(&m, &fault(0x20000, 0b1100, true), None),
            Decision::Fatal(FatalReason::HardwareReservedBit)
        );
        assert_eq!(
            classify(&m, &fault(0x20000, 0b10_0100, true), None),
            Decision::Fatal(FatalReason::HardwareProtectionKey)
        );
        assert_eq!(
            classify(&m, &fault(0x20000, 0b100_0100, true), None),
            Decision::Fatal(FatalReason::HardwareShadowStack)
        );
    }
}

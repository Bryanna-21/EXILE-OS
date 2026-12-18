//! Region admission policy (F4): who may have what, where.
//!
//! The policy is enforced when a region is created and again when its protection
//! changes. It is stricter than the page-table layer on purpose: F3 refuses a bad
//! *page*; F4 refuses a bad *region* before any page is touched.
use super::{
    canonical::Half,
    permissions::{Protection, ProtectionError},
    region::{Backing, Region, RegionKind},
};
use crate::e3::vm::geometry::PAGE_SIZE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyError {
    Protection(ProtectionError),
    /// A guard region must have no access and no backing.
    GuardNotInaccessible,
    /// The kind forbids this protection (e.g. writable code, executable stack).
    KindProtection,
    /// The kind does not allow this backing.
    KindBacking,
    /// The region is in a half this address space may not use.
    HalfNotAllowed,
    TooLarge,
    /// A borrowed physical range that is zero, unaligned, wrapping or beyond the limit.
    BorrowedRange,
    /// User half mapping of borrowed physical memory is not enabled.
    UserBorrowedForbidden,
    /// The CPU has no NX bit, so a non-executable mapping cannot be expressed.
    NxUnsupported,
}

impl From<ProtectionError> for PolicyError {
    fn from(e: ProtectionError) -> Self {
        Self::Protection(e)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionPolicy {
    /// The half this address space maps into (a process space is `User`).
    pub allowed_half: Half,
    pub nx_supported: bool,
    /// Highest physical address (exclusive) a borrowed range may reach.
    pub physical_limit: u64,
    pub max_region_pages: u64,
    /// Allow `Backing::Borrowed` regions in the user half.
    pub allow_user_borrowed: bool,
}

impl RegionPolicy {
    pub const fn user(nx_supported: bool, physical_limit: u64) -> Self {
        Self {
            allowed_half: Half::User,
            nx_supported,
            physical_limit,
            max_region_pages: 1 << 20,
            allow_user_borrowed: false,
        }
    }
    pub const fn kernel(nx_supported: bool, physical_limit: u64) -> Self {
        Self {
            allowed_half: Half::Kernel,
            nx_supported,
            physical_limit,
            max_region_pages: 1 << 20,
            allow_user_borrowed: false,
        }
    }

    fn check_prot_for_kind(&self, kind: RegionKind, prot: Protection) -> Result<(), PolicyError> {
        if kind == RegionKind::Guard {
            return if prot.is_none() {
                Ok(())
            } else {
                Err(PolicyError::GuardNotInaccessible)
            };
        }
        prot.validate_mapped()?;
        if !self.nx_supported && !prot.execute {
            return Err(PolicyError::NxUnsupported);
        }
        let ok = match kind {
            RegionKind::Code => prot.execute && !prot.write,
            RegionKind::Stack => prot.write && !prot.execute,
            RegionKind::Data | RegionKind::Heap | RegionKind::Device => !prot.execute,
            RegionKind::Guard => false,
        };
        if ok {
            Ok(())
        } else {
            Err(PolicyError::KindProtection)
        }
    }

    pub fn validate(&self, region: &Region) -> Result<(), PolicyError> {
        if region.range.half() != self.allowed_half {
            return Err(PolicyError::HalfNotAllowed);
        }
        if region.range.pages() > self.max_region_pages {
            return Err(PolicyError::TooLarge);
        }
        self.check_prot_for_kind(region.kind, region.prot)?;
        match (region.kind, region.backing) {
            (RegionKind::Guard, Backing::None) => {}
            (RegionKind::Guard, _) => return Err(PolicyError::GuardNotInaccessible),
            (_, Backing::None) => return Err(PolicyError::KindBacking),
            (RegionKind::Device, Backing::Borrowed { .. }) => {}
            (RegionKind::Device, _) => return Err(PolicyError::KindBacking),
            (RegionKind::Code, Backing::Demand) | (RegionKind::Stack, Backing::Borrowed { .. }) => {
                return Err(PolicyError::KindBacking);
            }
            _ => {}
        }
        if let Backing::Borrowed { phys_base } = region.backing {
            if region.range.half() == Half::User && !self.allow_user_borrowed {
                return Err(PolicyError::UserBorrowedForbidden);
            }
            if phys_base == 0 || phys_base % PAGE_SIZE != 0 {
                return Err(PolicyError::BorrowedRange);
            }
            let end = phys_base
                .checked_add(region.range.len())
                .ok_or(PolicyError::BorrowedRange)?;
            if end > self.physical_limit {
                return Err(PolicyError::BorrowedRange);
            }
        }
        Ok(())
    }

    /// Whether `region` may be given protection `new`.
    pub fn validate_protection_change(
        &self,
        region: &Region,
        new: Protection,
    ) -> Result<(), PolicyError> {
        if region.is_guard() {
            return Err(PolicyError::GuardNotInaccessible);
        }
        self.check_prot_for_kind(region.kind, new)
    }
}

#[cfg(test)]
mod tests {
    use super::super::region::test_support::region;
    use super::*;

    const LIMIT: u64 = 1 << 36;
    fn user() -> RegionPolicy {
        RegionPolicy::user(true, LIMIT)
    }

    #[test]
    fn w_xor_x_and_empty_are_refused_for_every_kind() {
        let wx = Protection {
            read: true,
            write: true,
            execute: true,
        };
        for kind in [
            RegionKind::Data,
            RegionKind::Code,
            RegionKind::Stack,
            RegionKind::Heap,
        ] {
            let r = region(1, 0x10000, 1, wx, kind, Backing::Anonymous);
            assert_eq!(
                user().validate(&r),
                Err(PolicyError::Protection(ProtectionError::WriteExecute)),
                "{kind:?}"
            );
        }
        let none = region(
            1,
            0x10000,
            1,
            Protection::NONE,
            RegionKind::Data,
            Backing::Anonymous,
        );
        assert_eq!(
            user().validate(&none),
            Err(PolicyError::Protection(ProtectionError::Empty))
        );
    }

    #[test]
    fn kinds_constrain_protection_and_backing() {
        let p = user();
        assert_eq!(
            p.validate(&region(
                1,
                0x10000,
                1,
                Protection::RW,
                RegionKind::Code,
                Backing::Anonymous
            )),
            Err(PolicyError::KindProtection)
        );
        assert!(
            p.validate(&region(
                1,
                0x10000,
                1,
                Protection::RX,
                RegionKind::Code,
                Backing::Anonymous
            ))
            .is_ok()
        );
        assert_eq!(
            p.validate(&region(
                1,
                0x10000,
                1,
                Protection::RX,
                RegionKind::Code,
                Backing::Demand
            )),
            Err(PolicyError::KindBacking)
        );
        assert_eq!(
            p.validate(&region(
                1,
                0x10000,
                1,
                Protection::READ,
                RegionKind::Stack,
                Backing::Anonymous
            )),
            Err(PolicyError::KindProtection)
        );
        assert_eq!(
            p.validate(&region(
                1,
                0x10000,
                1,
                Protection::RX,
                RegionKind::Data,
                Backing::Anonymous
            )),
            Err(PolicyError::KindProtection)
        );
        assert_eq!(
            p.validate(&region(
                1,
                0x10000,
                1,
                Protection::RW,
                RegionKind::Device,
                Backing::Anonymous
            )),
            Err(PolicyError::KindBacking)
        );
        assert_eq!(
            p.validate(&region(
                1,
                0x10000,
                1,
                Protection::RW,
                RegionKind::Data,
                Backing::None
            )),
            Err(PolicyError::KindBacking)
        );
    }

    #[test]
    fn guards_must_be_inaccessible_and_unbacked() {
        let p = user();
        assert!(
            p.validate(&region(
                1,
                0x10000,
                1,
                Protection::NONE,
                RegionKind::Guard,
                Backing::None
            ))
            .is_ok()
        );
        assert_eq!(
            p.validate(&region(
                1,
                0x10000,
                1,
                Protection::READ,
                RegionKind::Guard,
                Backing::None
            )),
            Err(PolicyError::GuardNotInaccessible)
        );
        assert_eq!(
            p.validate(&region(
                1,
                0x10000,
                1,
                Protection::NONE,
                RegionKind::Guard,
                Backing::Anonymous
            )),
            Err(PolicyError::GuardNotInaccessible)
        );
    }

    #[test]
    fn halves_are_enforced_in_both_directions() {
        let k = region(
            1,
            0xffff_8000_0001_0000,
            1,
            Protection::RW,
            RegionKind::Data,
            Backing::Anonymous,
        );
        assert_eq!(user().validate(&k), Err(PolicyError::HalfNotAllowed));
        assert!(RegionPolicy::kernel(true, LIMIT).validate(&k).is_ok());
        let u = region(
            1,
            0x10000,
            1,
            Protection::RW,
            RegionKind::Data,
            Backing::Anonymous,
        );
        assert_eq!(
            RegionPolicy::kernel(true, LIMIT).validate(&u),
            Err(PolicyError::HalfNotAllowed)
        );
    }

    #[test]
    fn borrowed_physical_ranges_are_checked() {
        let mut p = user();
        let dev = |base| {
            region(
                1,
                0x10000,
                2,
                Protection::RW,
                RegionKind::Device,
                Backing::Borrowed { phys_base: base },
            )
        };
        assert_eq!(
            p.validate(&dev(0x9000)),
            Err(PolicyError::UserBorrowedForbidden)
        );
        p.allow_user_borrowed = true;
        assert!(p.validate(&dev(0x9000)).is_ok());
        assert_eq!(p.validate(&dev(0)), Err(PolicyError::BorrowedRange));
        assert_eq!(p.validate(&dev(0x9001)), Err(PolicyError::BorrowedRange));
        assert_eq!(
            p.validate(&dev(u64::MAX - 0xfff)),
            Err(PolicyError::BorrowedRange)
        );
        assert_eq!(
            p.validate(&dev(LIMIT - 0x1000)),
            Err(PolicyError::BorrowedRange),
            "last page fits, second does not"
        );
        assert!(p.validate(&dev(LIMIT - 0x2000)).is_ok());
    }

    #[test]
    fn nx_less_cpu_cannot_express_non_executable_regions() {
        let p = RegionPolicy::user(false, LIMIT);
        assert_eq!(
            p.validate(&region(
                1,
                0x10000,
                1,
                Protection::RW,
                RegionKind::Data,
                Backing::Anonymous
            )),
            Err(PolicyError::NxUnsupported)
        );
        assert!(
            p.validate(&region(
                1,
                0x10000,
                1,
                Protection::RX,
                RegionKind::Code,
                Backing::Anonymous
            ))
            .is_ok()
        );
    }

    #[test]
    fn protection_changes_respect_kind_and_size_cap() {
        let p = user();
        let code = region(
            1,
            0x10000,
            1,
            Protection::RX,
            RegionKind::Code,
            Backing::Anonymous,
        );
        assert_eq!(
            p.validate_protection_change(&code, Protection::RW),
            Err(PolicyError::KindProtection)
        );
        assert_eq!(
            p.validate_protection_change(&code, Protection::READ),
            Err(PolicyError::KindProtection),
            "code must stay executable"
        );
        let data = region(
            2,
            0x20000,
            1,
            Protection::RW,
            RegionKind::Data,
            Backing::Anonymous,
        );
        assert!(
            p.validate_protection_change(&data, Protection::READ)
                .is_ok()
        );
        let guard = region(
            3,
            0x30000,
            1,
            Protection::NONE,
            RegionKind::Guard,
            Backing::None,
        );
        assert!(
            p.validate_protection_change(&guard, Protection::READ)
                .is_err()
        );
        let mut small = user();
        small.max_region_pages = 1;
        assert_eq!(
            small.validate(&region(
                4,
                0x40000,
                2,
                Protection::RW,
                RegionKind::Data,
                Backing::Anonymous
            )),
            Err(PolicyError::TooLarge)
        );
    }
}

//! Typed view of raw page-table entries (F4).
//!
//! F3's `e3::vm::entry::Entry` validates and *builds* entries. `Pte` adds a decoded,
//! level-aware classification for reading existing tables (walks, census, audits):
//! the shape of an entry at a level is an enum, not a bag of flag tests. Validation
//! is delegated to `Entry::parse`, so both layers agree on what is well formed.
use super::permissions::Protection;
use crate::e3::vm::{
    entry::{Entry, EntryError, HUGE, NX, USER, WRITABLE},
    geometry::PHYS_ADDR_MASK,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PteError {
    /// Rejected by F3's entry validation (reserved bits, misalignment, W without NX...).
    Invalid(EntryError),
    /// Non-zero entry whose present bit is clear (software never writes these).
    NonPresentGarbage,
    /// A 1 GiB leaf; F3 does not support them.
    Huge1GiBUnsupported,
    /// The huge bit at the top level.
    HugeAtTopLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PteKind {
    Absent,
    Table {
        phys: u64,
        user: bool,
    },
    Leaf4k {
        phys: u64,
        prot: Protection,
        user: bool,
    },
    Huge2m {
        phys: u64,
        prot: Protection,
        user: bool,
    },
}

impl PteKind {
    pub const fn is_leaf(self) -> bool {
        matches!(self, Self::Leaf4k { .. } | Self::Huge2m { .. })
    }
    pub const fn physical(self) -> Option<u64> {
        match self {
            Self::Absent => None,
            Self::Table { phys, .. } | Self::Leaf4k { phys, .. } | Self::Huge2m { phys, .. } => {
                Some(phys)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pte(u64);

impl Pte {
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }
    pub const fn raw(self) -> u64 {
        self.0
    }
    pub const fn is_present(self) -> bool {
        self.0 & 1 != 0
    }

    /// Decodes the entry found at paging `level` (4 = PML4 ... 1 = PT).
    pub fn decode(self, level: u8) -> Result<PteKind, PteError> {
        let raw = self.0;
        if !self.is_present() {
            return if raw == 0 {
                Ok(PteKind::Absent)
            } else {
                Err(PteError::NonPresentGarbage)
            };
        }
        let user = raw & USER != 0;
        let huge = raw & HUGE != 0;
        match level {
            4 | 3 => {
                if huge {
                    return Err(if level == 4 {
                        PteError::HugeAtTopLevel
                    } else {
                        PteError::Huge1GiBUnsupported
                    });
                }
                Entry::parse(raw, level).map_err(PteError::Invalid)?;
                Ok(PteKind::Table {
                    phys: raw & PHYS_ADDR_MASK,
                    user,
                })
            }
            2 if !huge => {
                Entry::parse(raw, level).map_err(PteError::Invalid)?;
                Ok(PteKind::Table {
                    phys: raw & PHYS_ADDR_MASK,
                    user,
                })
            }
            2 => {
                Entry::parse(raw, 2).map_err(PteError::Invalid)?;
                Ok(PteKind::Huge2m {
                    phys: raw & PHYS_ADDR_MASK,
                    prot: Self::prot(raw),
                    user,
                })
            }
            1 => {
                Entry::parse(raw, 1).map_err(PteError::Invalid)?;
                Ok(PteKind::Leaf4k {
                    phys: raw & PHYS_ADDR_MASK,
                    prot: Self::prot(raw),
                    user,
                })
            }
            _ => Err(PteError::Invalid(EntryError::InvalidFlags)),
        }
    }

    fn prot(raw: u64) -> Protection {
        Protection {
            read: true,
            write: raw & WRITABLE != 0,
            execute: raw & NX == 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page_perms::Perms;

    const P: u64 = 0x20_0000;

    #[test]
    fn decodes_each_shape_consistently_with_f3_entries() {
        let perms = Perms {
            read: true,
            write: true,
            execute: false,
            user: true,
        };
        let leaf = Entry::leaf(0x9000, perms, true).unwrap().raw();
        assert_eq!(
            Pte::from_raw(leaf).decode(1),
            Ok(PteKind::Leaf4k {
                phys: 0x9000,
                prot: Protection::RW,
                user: true
            })
        );
        let table = Entry::table(0x5000, false).unwrap().raw();
        assert_eq!(
            Pte::from_raw(table).decode(4),
            Ok(PteKind::Table {
                phys: 0x5000,
                user: false
            })
        );
        assert_eq!(
            Pte::from_raw(table).decode(2),
            Ok(PteKind::Table {
                phys: 0x5000,
                user: false
            })
        );
        let huge = Entry::huge_2m(
            P,
            Perms {
                read: true,
                write: false,
                execute: true,
                user: true,
            },
            true,
        )
        .unwrap()
        .raw();
        assert_eq!(
            Pte::from_raw(huge).decode(2),
            Ok(PteKind::Huge2m {
                phys: P,
                prot: Protection::RX,
                user: true
            })
        );
        assert_eq!(Pte::from_raw(0).decode(3), Ok(PteKind::Absent));
        assert!(
            PteKind::Absent.physical().is_none()
                && PteKind::Leaf4k {
                    phys: 1,
                    prot: Protection::READ,
                    user: false
                }
                .is_leaf()
        );
    }

    #[test]
    fn malformed_entries_are_errors_not_silently_absent() {
        assert_eq!(
            Pte::from_raw(0x1000).decode(1),
            Err(PteError::NonPresentGarbage)
        );
        let table = Entry::table(0x5000, true).unwrap().raw();
        assert_eq!(
            Pte::from_raw(table | HUGE).decode(4),
            Err(PteError::HugeAtTopLevel)
        );
        assert_eq!(
            Pte::from_raw(table | HUGE).decode(3),
            Err(PteError::Huge1GiBUnsupported)
        );
        // Writable and executable leaf: rejected by the shared validator.
        let wx = 0x9000 | 1 | WRITABLE | USER;
        assert_eq!(
            Pte::from_raw(wx).decode(1),
            Err(PteError::Invalid(EntryError::InvalidFlags))
        );
        // Reserved bit set.
        assert_eq!(
            Pte::from_raw(table | (1 << 52)).decode(4),
            Err(PteError::Invalid(EntryError::ReservedBits))
        );
        assert!(Pte::from_raw(table).decode(0).is_err());
    }
}

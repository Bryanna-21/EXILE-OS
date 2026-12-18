//! Typed access requests and region protection (F4).
//!
//! `Protection` is what a *region* promises; `Perms` (page_perms.rs) is what a *page*
//! carries. The conversion is the single place where F4 policy is turned into F3
//! permissions, so the W^X rule cannot be bypassed by constructing `Perms` directly.
use super::canonical::Half;
use crate::page_perms::Perms;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
    Execute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectionError {
    /// No access at all; only guard regions may have this protection.
    Empty,
    /// Write or execute without read (the x86 page tables cannot express it).
    Unreadable,
    /// Writable and executable at once.
    WriteExecute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Protection {
    pub read: bool,
    pub write: bool,
    pub execute: bool,
}

impl Protection {
    pub const NONE: Self = Self {
        read: false,
        write: false,
        execute: false,
    };
    pub const READ: Self = Self {
        read: true,
        write: false,
        execute: false,
    };
    pub const RW: Self = Self {
        read: true,
        write: true,
        execute: false,
    };
    pub const RX: Self = Self {
        read: true,
        write: false,
        execute: true,
    };

    pub const fn is_none(self) -> bool {
        !self.read && !self.write && !self.execute
    }

    pub const fn allows(self, access: Access) -> bool {
        match access {
            Access::Read => self.read,
            Access::Write => self.write,
            Access::Execute => self.execute,
        }
    }

    /// Checks a protection that will be mapped (so `NONE` is rejected).
    pub fn validate_mapped(self) -> Result<(), ProtectionError> {
        if self.is_none() {
            return Err(ProtectionError::Empty);
        }
        if !self.read {
            return Err(ProtectionError::Unreadable);
        }
        if self.write && self.execute {
            return Err(ProtectionError::WriteExecute);
        }
        Ok(())
    }

    /// The F3 page permissions for this protection in `half`.
    pub fn to_perms(self, half: Half) -> Result<Perms, ProtectionError> {
        self.validate_mapped()?;
        Ok(Perms {
            read: self.read,
            write: self.write,
            execute: self.execute,
            user: half == Half::User,
        })
    }

    pub const fn from_perms(p: Perms) -> Self {
        Self {
            read: p.read,
            write: p.write,
            execute: p.execute,
        }
    }

    /// Reduces to the strongest protection implied by both (used for sanity checks).
    pub const fn intersect(self, other: Self) -> Self {
        Self {
            read: self.read && other.read,
            write: self.write && other.write,
            execute: self.execute && other.execute,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wx_is_never_representable_as_page_perms() {
        let wx = Protection {
            read: true,
            write: true,
            execute: true,
        };
        assert_eq!(wx.to_perms(Half::User), Err(ProtectionError::WriteExecute));
        assert_eq!(
            Protection::NONE.to_perms(Half::User),
            Err(ProtectionError::Empty)
        );
        let wo = Protection {
            read: false,
            write: true,
            execute: false,
        };
        assert_eq!(wo.to_perms(Half::Kernel), Err(ProtectionError::Unreadable));
        let xo = Protection {
            read: false,
            write: false,
            execute: true,
        };
        assert_eq!(xo.validate_mapped(), Err(ProtectionError::Unreadable));
    }

    #[test]
    fn conversion_round_trips_and_sets_class() {
        for p in [Protection::READ, Protection::RW, Protection::RX] {
            let u = p.to_perms(Half::User).unwrap();
            let k = p.to_perms(Half::Kernel).unwrap();
            assert!(u.user && !k.user);
            assert_eq!(Protection::from_perms(u), p);
            assert_eq!(Protection::from_perms(k), p);
        }
        assert!(Protection::RW.allows(Access::Write) && !Protection::RW.allows(Access::Execute));
        assert_eq!(Protection::RW.intersect(Protection::RX), Protection::READ);
    }
}

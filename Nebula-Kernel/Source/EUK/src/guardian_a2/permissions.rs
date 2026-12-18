//! Region permissions and W^X validation.
//! SPDX-License-Identifier: Apache-2.0

use super::error::{A2Error, Result};

const READ: u8 = 1;
const WRITE: u8 = 2;
const EXEC: u8 = 4;
const KNOWN: u8 = READ | WRITE | EXEC;

/// Permission set. Construction validates: unknown bits, an empty set and any
/// writable+executable combination are rejected, so an invalid value cannot
/// exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permissions(u8);

impl Permissions {
    pub const R: Permissions = Permissions(READ);
    pub const RW: Permissions = Permissions(READ | WRITE);
    pub const RX: Permissions = Permissions(READ | EXEC);

    /// Validated constructor from raw bits (as observed from a page table).
    pub const fn from_bits(bits: u8) -> Result<Self> {
        if bits & !KNOWN != 0 || bits == 0 {
            return Err(A2Error::InvalidPermissions);
        }
        if bits & WRITE != 0 && bits & EXEC != 0 {
            return Err(A2Error::WritableExecutable);
        }
        Ok(Self(bits))
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn readable(self) -> bool {
        self.0 & READ != 0
    }

    pub const fn writable(self) -> bool {
        self.0 & WRITE != 0
    }

    pub const fn executable(self) -> bool {
        self.0 & EXEC != 0
    }
}

/// True if raw observed bits are writable AND executable (a W^X violation
/// that `from_bits` refuses to represent). Unknown bits are ignored here.
pub const fn raw_is_wx(bits: u8) -> bool {
    bits & WRITE != 0 && bits & EXEC != 0
}

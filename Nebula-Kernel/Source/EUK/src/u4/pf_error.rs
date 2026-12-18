//! Decoding of the x86-64 page-fault error code (Intel SDM Vol. 3, 4.7). Pure.
use super::Error;

const P: u64 = 1 << 0;
const W: u64 = 1 << 1;
const U: u64 = 1 << 2;
const RSVD: u64 = 1 << 3;
const ID: u64 = 1 << 4;
const PK: u64 = 1 << 5;
const SS: u64 = 1 << 6;
const SGX: u64 = 1 << 15;
const KNOWN: u64 = P | W | U | RSVD | ID | PK | SS | SGX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
    Fetch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PfError {
    /// The page was present: a protection violation, not a missing translation.
    pub present: bool,
    pub write: bool,
    /// The access came from CPL 3.
    pub user: bool,
    /// A reserved bit was set in a paging-structure entry.
    pub reserved: bool,
    pub instruction: bool,
    pub protection_key: bool,
    pub shadow_stack: bool,
    pub sgx: bool,
}

impl PfError {
    /// Rejects codes with undefined bits: a corrupt frame must not be diagnosed as a clean
    /// fault.
    pub fn decode(code: u64) -> Result<Self, Error> {
        if code & !KNOWN != 0 {
            return Err(Error::BadErrorCode);
        }
        Ok(Self {
            present: code & P != 0,
            write: code & W != 0,
            user: code & U != 0,
            reserved: code & RSVD != 0,
            instruction: code & ID != 0,
            protection_key: code & PK != 0,
            shadow_stack: code & SS != 0,
            sgx: code & SGX != 0,
        })
    }

    /// Instruction fetch wins over the W bit (a fetch never sets W).
    pub fn access(&self) -> Access {
        if self.instruction {
            Access::Fetch
        } else if self.write {
            Access::Write
        } else {
            Access::Read
        }
    }
}

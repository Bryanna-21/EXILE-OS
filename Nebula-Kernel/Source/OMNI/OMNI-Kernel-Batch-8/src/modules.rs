//! Bounded discovery of Multiboot v1 payload modules.
//!
//! Module descriptors and names are loader-controlled input. This parser never dereferences
//! them directly: callers provide checked physical-memory readers. Names are compared as exact
//! byte strings and duplicate requested modules are rejected.

use crate::multiboot::{MAX_MODULES, MbError, PAGE};

pub const MODULE_DESCRIPTOR_BYTES: u64 = 16;
pub const MODULE_NAME_MAX: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Module {
    pub start: u64,
    pub end: u64,
    pub name_addr: u64,
}

impl Module {
    pub const fn len(&self) -> u64 {
        self.end - self.start
    }

    pub const fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

/// Find exactly one module with `wanted_name`.
///
/// `read_u32` and `read_u8` must return None for addresses outside the boot identity map.
/// All arithmetic, descriptor bounds, payload bounds, and C-string termination are validated.
/// The module payload must be nonempty, start above the null page, and end below `limit`.
pub fn find_named<F32, F8>(
    info: &[u8],
    limit: u64,
    wanted_name: &[u8],
    read_u32: F32,
    read_u8: F8,
) -> Result<Module, MbError>
where
    F32: Fn(u64) -> Option<u32>,
    F8: Fn(u64) -> Option<u8>,
{
    if info.len() < super::multiboot::INFO_BYTES || wanted_name.is_empty() {
        return Err(MbError::Modules);
    }
    let flags = u32::from_le_bytes(info[0..4].try_into().map_err(|_| MbError::Modules)?);
    if flags & (1 << 3) == 0 {
        return Err(MbError::Modules);
    }
    let count = u32::from_le_bytes(info[20..24].try_into().map_err(|_| MbError::Modules)?);
    let table = u32::from_le_bytes(info[24..28].try_into().map_err(|_| MbError::Modules)?) as u64;
    if count == 0 || count > MAX_MODULES || table < PAGE {
        return Err(MbError::Modules);
    }
    let table_end = table
        .checked_add(
            MODULE_DESCRIPTOR_BYTES
                .checked_mul(count as u64)
                .ok_or(MbError::Overflow)?,
        )
        .ok_or(MbError::Overflow)?;
    if table_end > limit {
        return Err(MbError::Modules);
    }

    let mut found = None;
    let mut ranges = [(0u64, 0u64); MAX_MODULES as usize];
    for index in 0..count as usize {
        let base = table
            .checked_add(MODULE_DESCRIPTOR_BYTES * index as u64)
            .ok_or(MbError::Overflow)?;
        let read = |offset: u64| read_u32(base.checked_add(offset)?).map(u64::from);
        let start = read(0).ok_or(MbError::Modules)?;
        let end = read(4).ok_or(MbError::Modules)?;
        let name_addr = read(8).ok_or(MbError::Modules)?;
        if start < PAGE
            || start >= end
            || end > limit
            || name_addr < PAGE
            || name_addr >= limit
            || read(12).is_none()
        {
            return Err(MbError::Modules);
        }
        if ranges[..index].iter().any(|&(s, e)| start < e && s < end) {
            return Err(MbError::Modules);
        }
        ranges[index] = (start, end);

        let mut name = [0u8; MODULE_NAME_MAX];
        let mut terminated = false;
        for (offset, slot) in name.iter_mut().enumerate() {
            let address = name_addr
                .checked_add(offset as u64)
                .ok_or(MbError::Overflow)?;
            if address >= limit {
                return Err(MbError::Modules);
            }
            let byte = read_u8(address).ok_or(MbError::Modules)?;
            if byte == 0 {
                terminated = true;
                break;
            }
            *slot = byte;
        }
        if !terminated {
            return Err(MbError::Modules);
        }
        let name_len = name.iter().position(|b| *b == 0).ok_or(MbError::Modules)?;
        if &name[..name_len] == wanted_name {
            if found.is_some() {
                return Err(MbError::Modules);
            }
            found = Some(Module {
                start,
                end,
                name_addr,
            });
        }
    }
    found.ok_or(MbError::Modules)
}

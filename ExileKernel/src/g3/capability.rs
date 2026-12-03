//! Bounded standard-capability traversal with alignment, range and cycle checks.
use super::{
    bdf::Bdf,
    config::{read_header, read_u16, read_u8, ConfigRead},
    Error, Result,
};

pub const MAX_CAPABILITIES: usize = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capability {
    pub id: u8,
    pub offset: u8,
    pub next: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapabilityList {
    items: [Option<Capability>; MAX_CAPABILITIES],
    len: u8,
}

impl CapabilityList {
    pub const fn empty() -> Self {
        Self { items: [None; MAX_CAPABILITIES], len: 0 }
    }

    pub fn len(&self) -> usize {
        self.len as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn get(&self, index: usize) -> Option<Capability> {
        self.items.get(index).copied().flatten()
    }

    /// Returns the first instance. Some capability IDs, notably vendor-specific
    /// capabilities, may legally occur more than once in a standard list.
    pub fn find(&self, id: u8) -> Option<Capability> {
        self.items[..self.len()]
            .iter()
            .flatten()
            .find(|cap| cap.id == id)
            .copied()
    }

    pub fn push(&mut self, cap: Capability) -> Result<()> {
        if self.len() >= MAX_CAPABILITIES {
            return Err(Error::CapabilityLimit);
        }
        self.items[self.len()] = Some(cap);
        self.len += 1;
        Ok(())
    }
}

pub fn discover<C: ConfigRead>(c: &mut C, b: Bdf) -> Result<CapabilityList> {
    let header = read_header(c, b)?;
    let pointer_offset = match header.header_type {
        0 | 1 => 0x34,
        2 => 0x14, // CardBus header layout
        _ => return Err(Error::UnsupportedHeaderType),
    };

    let status = read_u16(c, b, 0x06)?;
    if status & (1 << 4) == 0 {
        return Err(Error::CapabilityListAbsent);
    }

    let mut ptr = read_u8(c, b, pointer_offset)?;
    let mut seen = [0u64; 4];
    let mut list = CapabilityList::empty();

    while ptr != 0 {
        if !(0x40..=0xfc).contains(&ptr) || ptr & 3 != 0 {
            return Err(Error::BadCapabilityPointer);
        }

        let slot = ((ptr - 0x40) / 4) as usize;
        let bit = 1u64 << (slot % 64);
        if seen[slot / 64] & bit != 0 {
            return Err(Error::CapabilityCycle);
        }
        seen[slot / 64] |= bit;

        let id = read_u8(c, b, ptr as u16)?;
        let next = read_u8(c, b, ptr as u16 + 1)?;
        if id == 0 || id == 0xff {
            return Err(Error::BadCapabilityPointer);
        }
        // Vendor-specific capability entries may repeat; other standard IDs
        // are treated as unique to catch malformed or ambiguous lists.
        if id != 0x09 && list.find(id).is_some() {
            return Err(Error::DuplicateCapability);
        }

        list.push(Capability { id, offset: ptr, next })?;
        ptr = next;
    }

    Ok(list)
}

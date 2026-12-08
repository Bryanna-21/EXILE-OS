//! The set of memory objects the trap path depends on (IDT, GDT, TSS, IST stacks), with
//! structural validation. Pure: describes and checks addresses, never touches memory.
use super::Error;
use crate::u2::layout::{KERNEL_IMAGE_BASE, KERNEL_IMAGE_WINDOW};

pub const MAX_OBJECTS: usize = 12;
const PAGE: u64 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Object {
    pub name: &'static str,
    pub base: u64,
    pub len: u64,
}

impl Object {
    pub fn end(&self) -> u64 {
        self.base + self.len
    }
    /// First and last page base touched by the object.
    pub fn pages(&self) -> (u64, u64) {
        (self.base & !(PAGE - 1), (self.end() - 1) & !(PAGE - 1))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TrapMemory {
    items: [Option<Object>; MAX_OBJECTS],
    len: usize,
}

impl TrapMemory {
    pub const fn new() -> Self {
        Self { items: [None; MAX_OBJECTS], len: 0 }
    }

    /// Objects must be non-empty, 8-byte aligned, wrap-free, inside the kernel image window
    /// (they are all image statics) and disjoint from every object already added.
    pub fn add(&mut self, name: &'static str, base: u64, len: u64) -> Result<(), Error> {
        if len == 0 || base % 8 != 0 {
            return Err(Error::BadObject);
        }
        let end = base.checked_add(len).ok_or(Error::BadObject)?;
        if base < KERNEL_IMAGE_BASE || end > KERNEL_IMAGE_BASE + KERNEL_IMAGE_WINDOW {
            return Err(Error::OutsideImage);
        }
        if self.len == MAX_OBJECTS {
            return Err(Error::BadObject);
        }
        for o in self.iter() {
            if base < o.end() && o.base < end {
                return Err(Error::Overlap);
            }
        }
        self.items[self.len] = Some(Object { name, base, len });
        self.len += 1;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn iter(&self) -> impl Iterator<Item = &Object> {
        self.items[..self.len].iter().flatten()
    }

    /// The standard BSP set. `stacks` are `(name, base, len)`.
    pub fn bsp(
        idt: (u64, u64),
        gdt: (u64, u64),
        tss: (u64, u64),
        stacks: &[(&'static str, u64, u64)],
    ) -> Result<Self, Error> {
        let mut m = Self::new();
        m.add("idt", idt.0, idt.1)?;
        m.add("gdt", gdt.0, gdt.1)?;
        m.add("tss", tss.0, tss.1)?;
        for (n, b, l) in stacks {
            m.add(n, *b, *l)?;
        }
        Ok(m)
    }
}

//! x86-64 4-level page tables: entry encoding, a mapper over an abstract physical memory,
//! and the permission rules this kernel enforces (no writable+executable mapping, a
//! dedicated user window that holds only user mappings and nothing else).
//!
//! The mapper never dereferences a raw address: it works through `PhysMem`, which the boot
//! code implements over the identity map and the tests implement over a simulated memory.
//! TLB maintenance is the caller's job (`invlpg` / CR3 reload live in `kernel/`).

use crate::is_canonical;
use crate::nebula_memory_contract::{
    FrameAddr, FrameProvider, MemoryError, PhysAddr, PhysicalMemory,
};

pub const PAGE_SIZE: u64 = 4096;
pub const HUGE_SIZE: u64 = 2 * 1024 * 1024;
pub const ENTRIES: usize = 512;

pub const PRESENT: u64 = 1 << 0;
pub const WRITE: u64 = 1 << 1;
pub const USER: u64 = 1 << 2;
pub const HUGE: u64 = 1 << 7;
pub const NX: u64 = 1 << 63;
/// Bits 51:12 of an entry.
pub const ADDR_MASK: u64 = 0x000F_FFFF_FFFF_F000;
/// Physical addresses at or above this are refused (architectural maximum is 52 bits).
pub const PHYS_LIMIT: u64 = 1 << 52;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Perms {
    pub write: bool,
    pub exec: bool,
    pub user: bool,
}

impl Perms {
    pub const KERNEL_RO: Perms = Perms {
        write: false,
        exec: false,
        user: false,
    };
    pub const KERNEL_RW: Perms = Perms {
        write: true,
        exec: false,
        user: false,
    };
    pub const KERNEL_RX: Perms = Perms {
        write: false,
        exec: true,
        user: false,
    };
    pub const USER_RO: Perms = Perms {
        write: false,
        exec: false,
        user: true,
    };
    pub const USER_RW: Perms = Perms {
        write: true,
        exec: false,
        user: true,
    };
    pub const USER_RX: Perms = Perms {
        write: false,
        exec: true,
        user: true,
    };

    fn leaf_flags(self) -> u64 {
        PRESENT
            | if self.write { WRITE } else { 0 }
            | if self.user { USER } else { 0 }
            | if self.exec { 0 } else { NX }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MapError {
    Misaligned,
    NonCanonical,
    PhysRange,
    /// Requested mapping is both writable and executable.
    WxViolation,
    /// A user mapping outside the user window, or a kernel mapping inside it.
    UserWindow,
    NoFrame,
    AlreadyMapped,
    /// A 4 KiB operation hit a 2 MiB mapping, or the reverse.
    HugeConflict,
    NotMapped,
    Overflow,
    FreeFrame,
    PhysicalAccess,
    BackendUnavailable,
}

/// Compatibility marker for the source-shared, fallible physical-memory contract.
pub trait PhysMem: PhysicalMemory {}
impl<T: PhysicalMemory> PhysMem for T {}

/// Compatibility marker for the source-shared, lease-aware frame-provider contract.
pub trait FrameSource: FrameProvider {}
impl<T: FrameProvider> FrameSource for T {}

fn map_memory_error(error: MemoryError) -> MapError {
    match error {
        MemoryError::Misaligned => MapError::Misaligned,
        MemoryError::AddressOutOfRange => MapError::PhysRange,
        MemoryError::AddressOverflow => MapError::Overflow,
        MemoryError::OutOfFrames => MapError::NoFrame,
        MemoryError::NotAllocated | MemoryError::OwnershipMismatch => MapError::FreeFrame,
        MemoryError::WriteExecuteViolation => MapError::WxViolation,
        MemoryError::MappingExists => MapError::AlreadyMapped,
        MemoryError::NotMapped => MapError::NotMapped,
        MemoryError::PhysicalAccessFailed => MapError::PhysicalAccess,
        _ => MapError::BackendUnavailable,
    }
}

fn read_phys<M: PhysMem + ?Sized>(mem: &M, phys: u64) -> Result<u64, MapError> {
    let address = PhysAddr::new(phys).map_err(map_memory_error)?;
    mem.read_u64(address).map_err(map_memory_error)
}

fn write_phys<M: PhysMem + ?Sized>(mem: &mut M, phys: u64, value: u64) -> Result<(), MapError> {
    let address = PhysAddr::new(phys).map_err(map_memory_error)?;
    mem.write_u64(address, value).map_err(map_memory_error)
}

fn zero_phys_frame<M: PhysMem + ?Sized>(mem: &mut M, phys: u64) -> Result<(), MapError> {
    let frame = FrameAddr::new(phys).map_err(map_memory_error)?;
    mem.zero_frame(frame).map_err(map_memory_error)
}

fn allocate_frame<A: FrameSource + ?Sized>(frames: &mut A) -> Result<u64, MapError> {
    frames
        .allocate_frame()
        .map(|frame| frame.get())
        .map_err(map_memory_error)
}

fn release_frame<A: FrameSource + ?Sized>(frames: &mut A, phys: u64) -> Result<(), MapError> {
    let frame = FrameAddr::new(phys).map_err(map_memory_error)?;
    frames.release_frame(frame).map_err(map_memory_error)
}

/// Half-open virtual range `[start, end)` reserved for user mappings.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct UserWindow {
    pub start: u64,
    pub end: u64,
}

impl UserWindow {
    pub fn contains(&self, virt: u64, len: u64) -> bool {
        match virt.checked_add(len) {
            Some(e) => virt >= self.start && e <= self.end,
            None => false,
        }
    }
    fn overlaps(&self, virt: u64, len: u64) -> bool {
        match virt.checked_add(len) {
            Some(e) => virt < self.end && e > self.start,
            None => true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Translation {
    pub phys: u64,
    pub size: u64,
    /// Effective permissions: write and user are the AND over all levels, exec is false if
    /// any level has NX.
    pub write: bool,
    pub exec: bool,
    pub user: bool,
}

pub struct Mapper<'a, M: PhysMem, A: FrameSource> {
    mem: &'a mut M,
    frames: &'a mut A,
    root: u64,
    window: UserWindow,
}

fn indexes(virt: u64) -> [usize; 4] {
    [
        ((virt >> 39) & 0x1FF) as usize,
        ((virt >> 30) & 0x1FF) as usize,
        ((virt >> 21) & 0x1FF) as usize,
        ((virt >> 12) & 0x1FF) as usize,
    ]
}

impl<'a, M: PhysMem, A: FrameSource> Mapper<'a, M, A> {
    /// Allocate and zero a fresh root table.
    pub fn new(mem: &'a mut M, frames: &'a mut A, window: UserWindow) -> Result<Self, MapError> {
        let root = allocate_frame(frames)?;
        if let Err(error) = zero_phys_frame(mem, root) {
            let _ = release_frame(frames, root);
            return Err(error);
        }
        Ok(Mapper {
            mem,
            frames,
            root,
            window,
        })
    }

    /// Continue editing an existing root.
    pub fn from_root(
        mem: &'a mut M,
        frames: &'a mut A,
        root: u64,
        window: UserWindow,
    ) -> Result<Self, MapError> {
        if root % PAGE_SIZE != 0 || root >= PHYS_LIMIT || root == 0 {
            return Err(MapError::PhysRange);
        }
        Ok(Mapper {
            mem,
            frames,
            root,
            window,
        })
    }

    pub fn root(&self) -> u64 {
        self.root
    }

    fn check_common(&self, virt: u64, phys: u64, size: u64, perms: Perms) -> Result<(), MapError> {
        if virt % size != 0 || phys % size != 0 {
            return Err(MapError::Misaligned);
        }
        if !is_canonical(virt) {
            return Err(MapError::NonCanonical);
        }
        match phys.checked_add(size) {
            Some(e) if e <= PHYS_LIMIT => {}
            _ => return Err(MapError::PhysRange),
        }
        if perms.write && perms.exec {
            return Err(MapError::WxViolation);
        }
        // A user mapping must lie wholly inside the window; a kernel mapping must not touch it.
        if perms.user {
            if !self.window.contains(virt, size) {
                return Err(MapError::UserWindow);
            }
        } else if self.window.overlaps(virt, size) {
            return Err(MapError::UserWindow);
        }
        Ok(())
    }

    /// Return the next-level table for `index`, creating it if `create`. `user` makes sure
    /// the entry carries the USER bit so ring 3 can walk through it (leaf bits still decide).
    fn descend(
        &mut self,
        table: u64,
        index: usize,
        user: bool,
        create: bool,
        level_is_pd: bool,
    ) -> Result<Option<u64>, MapError> {
        let slot = table + index as u64 * 8;
        let entry = read_phys(&*self.mem, slot)?;
        if entry & PRESENT != 0 {
            if entry & HUGE != 0 {
                // PDPT/PD entry that is a large page, not a table.
                let _ = level_is_pd;
                return Err(MapError::HugeConflict);
            }
            if user && entry & USER == 0 {
                write_phys(self.mem, slot, entry | USER)?;
            }
            return Ok(Some(entry & ADDR_MASK));
        }
        if !create {
            return Ok(None);
        }
        let frame = allocate_frame(self.frames)?;
        if let Err(error) = zero_phys_frame(self.mem, frame) {
            let _ = release_frame(self.frames, frame);
            return Err(error);
        }
        if let Err(error) = write_phys(
            self.mem,
            slot,
            frame | PRESENT | WRITE | if user { USER } else { 0 },
        ) {
            let _ = release_frame(self.frames, frame);
            return Err(error);
        }
        Ok(Some(frame))
    }

    /// Allocate, zero and map one owned user page. On mapping failure the new frame is released.
    /// Any page-table frames allocated before the failure remain owned by this mapper and must
    /// be reclaimed with `destroy_tables` when the surrounding transaction aborts.
    pub fn map_allocated_4k(&mut self, virt: u64, perms: Perms) -> Result<u64, MapError> {
        let phys = allocate_frame(self.frames)?;
        if let Err(error) = zero_phys_frame(self.mem, phys) {
            let _ = release_frame(self.frames, phys);
            return Err(error);
        }
        if let Err(error) = self.map_4k(virt, phys, perms) {
            let _ = release_frame(self.frames, phys);
            return Err(error);
        }
        Ok(phys)
    }

    /// Unmap a caller-owned leaf and return its physical frame to the allocator.
    /// The address space must not be active on a CPU; no TLB shootdown is performed.
    pub fn unmap_release_4k(&mut self, virt: u64) -> Result<u64, MapError> {
        let phys = self.unmap_4k(virt)?;
        release_frame(self.frames, phys)?;
        Ok(phys)
    }

    pub fn map_4k(&mut self, virt: u64, phys: u64, perms: Perms) -> Result<(), MapError> {
        self.check_common(virt, phys, PAGE_SIZE, perms)?;
        let ix = indexes(virt);
        let pdpt = self
            .descend(self.root, ix[0], perms.user, true, false)?
            .ok_or(MapError::NoFrame)?;
        let pd = self
            .descend(pdpt, ix[1], perms.user, true, false)?
            .ok_or(MapError::NoFrame)?;
        let pt = self
            .descend(pd, ix[2], perms.user, true, true)?
            .ok_or(MapError::NoFrame)?;
        let slot = pt + ix[3] as u64 * 8;
        if read_phys(&*self.mem, slot)? & PRESENT != 0 {
            return Err(MapError::AlreadyMapped);
        }
        write_phys(self.mem, slot, phys | perms.leaf_flags())?;
        Ok(())
    }

    pub fn map_2m(&mut self, virt: u64, phys: u64, perms: Perms) -> Result<(), MapError> {
        self.check_common(virt, phys, HUGE_SIZE, perms)?;
        let ix = indexes(virt);
        let pdpt = self
            .descend(self.root, ix[0], perms.user, true, false)?
            .ok_or(MapError::NoFrame)?;
        let pd = self
            .descend(pdpt, ix[1], perms.user, true, false)?
            .ok_or(MapError::NoFrame)?;
        let slot = pd + ix[2] as u64 * 8;
        let existing = read_phys(&*self.mem, slot)?;
        if existing & PRESENT != 0 {
            return Err(if existing & HUGE != 0 {
                MapError::AlreadyMapped
            } else {
                MapError::HugeConflict
            });
        }
        write_phys(self.mem, slot, phys | perms.leaf_flags() | HUGE)?;
        Ok(())
    }

    /// Map `len` bytes (a multiple of 4 KiB) page by page.
    pub fn map_range_4k(
        &mut self,
        virt: u64,
        phys: u64,
        len: u64,
        perms: Perms,
    ) -> Result<(), MapError> {
        if len % PAGE_SIZE != 0 {
            return Err(MapError::Misaligned);
        }
        virt.checked_add(len).ok_or(MapError::Overflow)?;
        phys.checked_add(len).ok_or(MapError::Overflow)?;
        let mut off = 0;
        while off < len {
            self.map_4k(virt + off, phys + off, perms)?;
            off += PAGE_SIZE;
        }
        Ok(())
    }

    /// Map with 2 MiB pages where both addresses are 2 MiB aligned and enough remains,
    /// falling back to 4 KiB pages for the ragged ends.
    pub fn map_range_best(
        &mut self,
        virt: u64,
        phys: u64,
        len: u64,
        perms: Perms,
    ) -> Result<(), MapError> {
        if len % PAGE_SIZE != 0 {
            return Err(MapError::Misaligned);
        }
        virt.checked_add(len).ok_or(MapError::Overflow)?;
        phys.checked_add(len).ok_or(MapError::Overflow)?;
        let mut off = 0;
        while off < len {
            let v = virt + off;
            let p = phys + off;
            if v % HUGE_SIZE == 0 && p % HUGE_SIZE == 0 && len - off >= HUGE_SIZE {
                self.map_2m(v, p, perms)?;
                off += HUGE_SIZE;
            } else {
                self.map_4k(v, p, perms)?;
                off += PAGE_SIZE;
            }
        }
        Ok(())
    }

    /// Remove a 4 KiB mapping and return the frame it pointed at. Does not free the frame
    /// and does not flush the TLB.
    pub fn unmap_4k(&mut self, virt: u64) -> Result<u64, MapError> {
        if virt % PAGE_SIZE != 0 {
            return Err(MapError::Misaligned);
        }
        if !is_canonical(virt) {
            return Err(MapError::NonCanonical);
        }
        let ix = indexes(virt);
        let pdpt = self
            .descend(self.root, ix[0], false, false, false)?
            .ok_or(MapError::NotMapped)?;
        let pd = self
            .descend(pdpt, ix[1], false, false, false)?
            .ok_or(MapError::NotMapped)?;
        let pt = self
            .descend(pd, ix[2], false, false, true)?
            .ok_or(MapError::NotMapped)?;
        let slot = pt + ix[3] as u64 * 8;
        let e = read_phys(&*self.mem, slot)?;
        if e & PRESENT == 0 {
            return Err(MapError::NotMapped);
        }
        write_phys(self.mem, slot, 0)?;
        Ok(e & ADDR_MASK)
    }

    pub fn translate(&self, virt: u64) -> Option<Translation> {
        translate(&*self.mem, self.root, virt)
    }

    pub fn translate_checked(&self, virt: u64) -> Result<Option<Translation>, MapError> {
        translate_checked(&*self.mem, self.root, virt)
    }

    /// Reclaim every page-table frame and every allocator-owned user leaf frame in this space.
    ///
    /// Every USER leaf must have been allocated from this mapper's FrameSource; do not use
    /// this for externally owned user mappings. Kernel/supervisor leaves are never freed. The
    /// address space must be inactive on every CPU, with required TLB invalidation completed.
    pub fn destroy_owned_user_space(self) -> Result<(), MapError> {
        reclaim_user_table(self.mem, self.frames, self.root, 4)
    }

    /// Reclaim every page-table frame owned by this mapper, including its root.
    ///
    /// Leaf frames are deliberately not freed: they may be kernel identity mappings or
    /// caller-owned user pages. The caller must first unmap and reclaim any owned leaf frames,
    /// and must ensure this address space is not active on any CPU.
    pub fn destroy_tables(self) -> Result<(), MapError> {
        reclaim_table(self.mem, self.frames, self.root, 4)
    }
}

fn reclaim_user_table<M: PhysMem, A: FrameSource>(
    mem: &mut M,
    frames: &mut A,
    table: u64,
    level: u8,
) -> Result<(), MapError> {
    for index in 0..ENTRIES {
        let slot = table + index as u64 * 8;
        let entry = read_phys(mem, slot)?;
        if entry & PRESENT == 0 {
            continue;
        }
        if level == 1 {
            if entry & USER != 0 {
                release_frame(frames, entry & ADDR_MASK)?;
            }
            continue;
        }
        if entry & HUGE != 0 {
            if level != 2 {
                return Err(MapError::HugeConflict);
            }
            if entry & USER != 0 {
                let base = entry & ADDR_MASK & !(HUGE_SIZE - 1);
                for offset in (0..HUGE_SIZE).step_by(PAGE_SIZE as usize) {
                    release_frame(frames, base + offset)?;
                }
            }
            continue;
        }
        reclaim_user_table(mem, frames, entry & ADDR_MASK, level - 1)?;
    }
    release_frame(frames, table)?;
    Ok(())
}

fn reclaim_table<M: PhysMem, A: FrameSource>(
    mem: &mut M,
    frames: &mut A,
    table: u64,
    level: u8,
) -> Result<(), MapError> {
    for index in 0..ENTRIES {
        let entry = read_phys(mem, table + index as u64 * 8)?;
        if entry & PRESENT == 0 || level == 1 || entry & HUGE != 0 {
            continue;
        }
        let child = entry & ADDR_MASK;
        reclaim_table(mem, frames, child, level - 1)?;
    }
    release_frame(frames, table)?;
    Ok(())
}

/// Fallible software page walk. Physical-memory access failures are not mistaken for
/// an unmapped page.
pub fn translate_checked<M: PhysMem>(
    mem: &M,
    root: u64,
    virt: u64,
) -> Result<Option<Translation>, MapError> {
    if !is_canonical(virt) {
        return Ok(None);
    }
    let ix = indexes(virt);
    let mut table = root;
    let mut write = true;
    let mut user = true;
    let mut exec = true;
    for (level, &i) in ix.iter().enumerate() {
        let e = read_phys(mem, table + i as u64 * 8)?;
        if e & PRESENT == 0 {
            return Ok(None);
        }
        write &= e & WRITE != 0;
        user &= e & USER != 0;
        exec &= e & NX == 0;
        let is_leaf = level == 3 || (level == 2 && e & HUGE != 0);
        if level < 2 && e & HUGE != 0 {
            return Ok(None);
        }
        if is_leaf {
            let size = if level == 3 { PAGE_SIZE } else { HUGE_SIZE };
            let base = e & ADDR_MASK & !(size - 1);
            return Ok(Some(Translation {
                phys: base + (virt & (size - 1)),
                size,
                write,
                exec,
                user,
            }));
        }
        table = e & ADDR_MASK;
    }
    Ok(None)
}

/// Compatibility helper for existing read-only probes; use translate_checked in fallible paths.
pub fn translate<M: PhysMem>(mem: &M, root: u64, virt: u64) -> Option<Translation> {
    translate_checked(mem, root, virt).ok().flatten()
}

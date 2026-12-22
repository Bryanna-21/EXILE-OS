//! H2-owned page-table frame adapter for U2.
//! H1 remains the physical inventory and allocator. Every chunk held here has
//! an H2 PageTable ownership handle retained for the active address space.
use super::Error;
use crate::d5_address_space::FrameAlloc;
use crate::h2::{AllocationConstraints, FrameOwner, H2FrameHandle, H2Memory};
use crate::nebula_memory_contract::{FrameAddr, FrameProvider, MemoryError};

pub const CHUNK_PAGES: u64 = 64;
pub const MAX_CHUNKS: usize = 24;
const FREE_CAP: usize = 256;
const PAGE: u64 = 4096;

pub struct KernelFrames<'a, 'h, const R: usize, const A: usize, const N: usize> {
    memory: &'a mut H2Memory<'h, R, A, N>,
    chunks: [Option<H2FrameHandle>; MAX_CHUNKS],
    next: u64,
    end: u64,
    free: [u64; FREE_CAP],
    nfree: usize,
}

impl<'a, 'h, const R: usize, const A: usize, const N: usize> KernelFrames<'a, 'h, R, A, N> {
    pub fn new(memory: &'a mut H2Memory<'h, R, A, N>) -> Self {
        Self {
            memory,
            chunks: core::array::from_fn(|_| None),
            next: 0,
            end: 0,
            free: [0; FREE_CAP],
            nfree: 0,
        }
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.iter().flatten().count()
    }

    /// Temporarily lends the existing H2 owner to another frame-source adapter.
    /// The borrow prevents KernelFrames from allocating or releasing chunks while
    /// the adapter is alive; existing U2 chunk handles remain owned by H2.
    pub fn h2_memory_mut(&mut self) -> &mut H2Memory<'h, R, A, N> {
        self.memory
    }

    /// Allocates an H2-owned lease without exposing the underlying H2Memory.
    pub fn allocate_owned(
        &mut self,
        owner: FrameOwner,
        constraints: AllocationConstraints,
    ) -> Result<H2FrameHandle, crate::h2::H2Error> {
        self.memory.allocate(owner, constraints)
    }

    /// Releases an H2-owned lease.
    pub fn release_owned(&mut self, handle: &mut H2FrameHandle) -> Result<(), crate::h2::H2Error> {
        self.memory.release(handle)
    }

    /// Returns the owner recorded by H2 for this lease.
    pub fn owner_of(&self, handle: &H2FrameHandle) -> Result<FrameOwner, crate::h2::H2Error> {
        self.memory.owner(handle)
    }

    /// Audits H2 ownership invariants.
    pub fn audit_ownership(&self) -> Result<(), crate::h2::H2Error> {
        self.memory.audit()
    }

    /// Returns the H2 ownership and H1 frame accounting snapshot.
    pub fn ownership_stats(&self) -> crate::h2::stats::H2Stats {
        self.memory.stats()
    }

    fn in_chunk(&self, pa: u64) -> bool {
        self.chunks.iter().flatten().any(|h| {
            let start = h.physical();
            let end = start.saturating_add(h.pages().saturating_mul(PAGE));
            start <= pa && pa < end
        })
    }

    /// Releases all chunks. Failed releases retain their ownership handles for retry.
    pub fn release_all(&mut self) -> Result<(), Error> {
        let mut failed = false;

        for i in 0..MAX_CHUNKS {
            if let Some(mut handle) = self.chunks[i].take() {
                if self.memory.release(&mut handle).is_err() {
                    self.chunks[i] = Some(handle);
                    failed = true;
                }
            }
        }

        self.next = 0;
        self.end = 0;
        self.nfree = 0;

        if failed {
            Err(Error::TableCorrupt)
        } else {
            Ok(())
        }
    }
}

impl<const R: usize, const A: usize, const N: usize> FrameProvider
    for KernelFrames<'_, '_, R, A, N>
{
    fn allocate_frame(&mut self) -> Result<FrameAddr, MemoryError> {
        let pa = if self.nfree > 0 {
            self.nfree -= 1;
            self.free[self.nfree]
        } else {
            if self.next == self.end {
                let slot = self
                    .chunks
                    .iter()
                    .position(Option::is_none)
                    .ok_or(MemoryError::OutOfFrames)?;

                let handle = match self.memory.allocate(
                    FrameOwner::PageTable,
                    AllocationConstraints::new(CHUNK_PAGES),
                ) {
                    Ok(handle) => handle,
                    Err(_) => self
                        .memory
                        .allocate(FrameOwner::PageTable, AllocationConstraints::new(1))
                        .map_err(|_| MemoryError::OutOfFrames)?,
                };

                let start = handle.physical();
                let bytes = handle
                    .pages()
                    .checked_mul(PAGE)
                    .ok_or(MemoryError::AddressOverflow)?;
                let end = start
                    .checked_add(bytes)
                    .ok_or(MemoryError::AddressOverflow)?;

                // Retain ownership before exposing any frame from this chunk.
                self.chunks[slot] = Some(handle);
                self.next = start;
                self.end = end;
            }

            let pa = self.next;
            self.next = self
                .next
                .checked_add(PAGE)
                .ok_or(MemoryError::AddressOverflow)?;
            pa
        };

        FrameAddr::new(pa)
    }

    fn release_frame(&mut self, frame: FrameAddr) -> Result<(), MemoryError> {
        let pa = frame.get();
        if !self.in_chunk(pa) {
            return Err(MemoryError::NotAllocated);
        }
        if self.free[..self.nfree].contains(&pa) || (pa >= self.next && pa < self.end) {
            return Err(MemoryError::NotAllocated);
        }
        if self.nfree == FREE_CAP {
            return Err(MemoryError::OutOfFrames);
        }

        self.free[self.nfree] = pa;
        self.nfree += 1;
        Ok(())
    }
}

impl<F: FrameProvider + ?Sized> FrameProvider for &mut F {
    fn allocate_frame(&mut self) -> Result<FrameAddr, MemoryError> {
        (**self).allocate_frame()
    }

    fn release_frame(&mut self, frame: FrameAddr) -> Result<(), MemoryError> {
        (**self).release_frame(frame)
    }
}
#[cfg(not(test))]
pub use live::*;

#[cfg(not(test))]
pub mod live {
    use super::super::Error;
    use super::super::boot_tables;
    use super::super::cr3::{Cr3Port, HwCr3};
    use super::super::direct_map::DirectMap;
    use super::super::kernel_template::{
        IdentityWindow, build_kernel_space, check_template, plan_image,
    };
    use super::super::layout::{self, DIRECT_MAP_LIMIT};
    use super::super::mapping_plan::MappingPlan;
    use super::super::mapping_transaction::with_txn;
    use super::super::segments::{KernelSegments, read_linker_symbols};
    use super::super::stack_map::plan_stack;
    use super::super::table_allocator::TableFrames;
    use super::super::tlb::HwTlb;
    use super::super::transition::{CpuSnapshot, TransitionInput, execute};
    use super::super::verification::{Expect, verify_kernel_space, verify_plan};
    use super::KernelFrames;
    use crate::d5_address_space::IdentityPhys;
    use crate::range::PhysRange;

    const PLAN_CAP: usize = 288;
    const COVER_CAP: usize = 288;
    static mut PLAN: MappingPlan<PLAN_CAP> = MappingPlan::new();
    static mut DIRECT: DirectMap<COVER_CAP> = DirectMap::new();
    pub const TABLE_CAP: usize = 1024;
    const JOURNAL: usize = 16;

    /// Serial output hooks supplied by the kernel (U2 owns no console).
    pub struct Hooks {
        pub text: fn(&str),
        pub hex: fn(u64),
        pub dec: fn(u64),
    }

    #[derive(Debug, Clone, Copy)]
    pub struct Outcome {
        pub root: u64,
        pub segments: KernelSegments,
        pub table_frames: usize,
        pub direct_pages: u64,
    }

    fn cpu_snapshot(cr3: u64) -> CpuSnapshot {
        let rip: u64;
        let rsp: u64;
        let rflags: u64;
        let efer_lo: u32;
        let efer_hi: u32;
        // SAFETY: reads of RIP/RSP/RFLAGS/EFER have no side effects; kernel runs at CPL0.
        unsafe {
            core::arch::asm!("lea {}, [rip]", out(reg) rip, options(nomem, nostack, preserves_flags));
            core::arch::asm!("mov {}, rsp", out(reg) rsp, options(nomem, nostack, preserves_flags));
            core::arch::asm!("pushfq", "pop {}", out(reg) rflags, options(nomem));
            core::arch::asm!("rdmsr", in("ecx") 0xC000_0080u32, out("eax") efer_lo, out("edx") efer_hi, options(nomem, nostack, preserves_flags));
        }
        CpuSnapshot {
            rip,
            rsp,
            rflags,
            cr3,
            efer: ((efer_hi as u64) << 32) | efer_lo as u64,
            online_cpus: 1,
        }
    }

    /// Builds the kernel address space and switches CR3 to it. On any `Err` the previous CR3 is
    /// still (or again) active and every table frame taken for the attempt has been returned.
    ///
    /// # Safety
    /// Single CPU, interrupts disabled, ring 0, bootstrap identity map still live, and called
    /// from code running at its high-half address.
    #[inline(never)]
    pub unsafe fn activate<const R: usize, const A: usize, const N: usize, I>(
        frames: &mut KernelFrames<'_, '_, R, A, N>,
        usable: I,
        _online_cpus: u32,
        hooks: &Hooks,
    ) -> Result<Outcome, Error>
    where
        I: IntoIterator<Item = PhysRange>,
    {
        layout::validate()?;
        let seg = KernelSegments::from_symbols(&read_linker_symbols())?;
        // SAFETY: the bootstrap map identity-maps [0, 1 GiB) writable; nothing else treats the
        // frames U2 owns as Rust objects while tables are built.
        let mut mem = unsafe { IdentityPhys::new(4096, DIRECT_MAP_LIMIT) };
        let mut port = HwCr3;
        let old_raw = port.read();
        let old_root = super::super::cr3::root_of(old_raw);

        let report = boot_tables::inspect(&mem, old_root, &seg)?;
        (hooks.text)("EUK: U2 bootstrap tables validated huge2m=");
        (hooks.dec)(report.huge_2m);
        (hooks.text)(" wx-leaves=");
        (hooks.dec)(report.writable_executable);
        (hooks.text)("\n");

        // SAFETY: single boot CPU; these statics are used only here, once.
        let plan = unsafe { &mut *core::ptr::addr_of_mut!(PLAN) };
        let direct = unsafe { &mut *core::ptr::addr_of_mut!(DIRECT) };
        let image = PhysRange::new(seg.phys_start, seg.phys_end)?;
        plan_image(plan, &seg)?;
        let stack = plan_stack(plan, &seg)?;
        let mut max_end = 0u64;
        let mut ranges = [None::<PhysRange>; COVER_CAP];
        let mut n = 0;
        for r in usable {
            if n == COVER_CAP {
                return Err(Error::PlanCapacity);
            }
            max_end = max_end.max(r.end());
            ranges[n] = Some(r);
            n += 1;
        }
        let direct_pages = direct.plan(plan, ranges[..n].iter().flatten().copied(), image)?;
        let limit = super::super::ranges::align_up_page(max_end.min(DIRECT_MAP_LIMIT))?
            .div_ceil(super::super::ranges::LARGE_PAGE)
            * super::super::ranges::LARGE_PAGE;
        let window = IdentityWindow::new(limit.min(DIRECT_MAP_LIMIT), image)?;
        (hooks.text)("EUK: U2 mapping plan valid mappings=");
        (hooks.dec)(plan.len() as u64);
        (hooks.text)(" pages=");
        (hooks.dec)(plan.pages());
        (hooks.text)(" guard=");
        (hooks.hex)(seg.guard.start().get());
        (hooks.text)("\n");

        let mut tables: TableFrames<&mut KernelFrames<'_, '_, R, A, N>, TABLE_CAP> =
            TableFrames::new(frames).with_exclusion(image);

        let built = with_txn::<_, _, TABLE_CAP, JOURNAL, _>(&mut mem, &mut tables, |txn| {
            let ks = build_kernel_space(txn, plan, &window)?;
            // Verified INSIDE the transaction: a failure frees every table just built.
            let exp = Expect {
                segments: &seg,
                direct,
                window: Some(&window),
            };
            check_template(&*txn.mem, ks.pml4, true)?;
            verify_plan(&*txn.mem, ks.pml4, plan)?;
            verify_kernel_space(&*txn.mem, ks.pml4, &exp)?;
            Ok(ks)
        });
        let (ks, summary) = match built {
            Ok(v) => v,
            Err(e) => {
                let _ = tables.allocator_mut().release_all();
                return Err(e);
            }
        };
        (hooks.text)("EUK: U2 kernel template built root=");
        (hooks.hex)(ks.pml4);
        (hooks.text)(" tables=");
        (hooks.dec)(summary.tables_allocated as u64);
        (hooks.text)(" window-2m=");
        (hooks.dec)(ks.window.pages_2m);
        (hooks.text)("\nEUK: U2 pre-activation verification ok\n");

        let input = TransitionInput {
            segments: &seg,
            stack,
            old_root,
            new_root: ks.pml4,
            cpu: cpu_snapshot(old_raw),
            phys_limit: DIRECT_MAP_LIMIT,
        };
        let exp = Expect {
            segments: &seg,
            direct: &*direct,
            window: Some(&window),
        };
        let new_root = ks.pml4;
        // SAFETY: preconditions are re-checked inside `execute`; single CPU, IF=0 (caller).
        let result = unsafe {
            execute(&mem, &mut port, &mut HwTlb, &input, |m| {
                let live = super::super::cr3::root_of(HwCr3.read());
                if live != new_root {
                    return Err(Error::ActiveCr3Mismatch);
                }
                verify_kernel_space(m, live, &exp).map(|_| ())
            })
        };
        if let Err(e) = result {
            let _ = tables.allocator_mut().release_all();
            return Err(e);
        }
        Ok(Outcome {
            root: new_root,
            segments: seg,
            table_frames: tables.len(),
            direct_pages,
        })
    }
}

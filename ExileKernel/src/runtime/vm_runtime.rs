//! Construction boundary joining H1/H2 ownership to E3/E4 process address spaces.
//!
//! The helper composes existing layers; it does not introduce another allocator,
//! page-table implementation, or CR3 path. The caller supplies the validated physical
//! page-table backend, TLB invalidator, and scrubber appropriate to its boot mapping.
use crate::{
    e3::vm::{
        backend::PageTableMemory,
        tlb::TlbInvalidator,
    },
    e4::{
        AddressSpace, CreateFailure, FrameScrubber, RegionPolicy,
        identity::SpaceHandle,
        table_allocator::TableQuota,
    },
    h2::H2Memory,
    e3::vm::space::VmConfig,
};

use super::frame_ownership::ProcessFrameSource;

/// E4 address space whose every frame lease is owned by the named process in H2.
pub type ProcessAddressSpace<
    'm,
    'a,
    B,
    T,
    Z,
    const R: usize,
    const A: usize,
    const H2N: usize,
    const SLOTS: usize,
    const TABLES: usize,
    const MAPS: usize,
    const REGIONS: usize,
> = AddressSpace<ProcessFrameSource<'m, 'a, R, A, H2N, SLOTS>, B, T, Z, TABLES, MAPS, REGIONS>;

/// Builds a process address space using the existing E3/E4 implementation and H2
/// as its only frame-ownership authority.
///
/// The returned space is constructed but inactive. The caller must retain the
/// H2 manager's exclusive borrow through the frame source's lifetime and must not
/// activate the root until the supplied backend is proven to map the executing
/// kernel code, stack, and required kernel services.
#[allow(clippy::too_many_arguments)]
pub fn create_process_address_space<
    'm,
    'a,
    B,
    T,
    Z,
    const R: usize,
    const A: usize,
    const H2N: usize,
    const SLOTS: usize,
    const TABLES: usize,
    const MAPS: usize,
    const REGIONS: usize,
>(
    handle: SpaceHandle,
    memory: &'m mut H2Memory<'a, R, A, H2N>,
    process_id: u64,
    backend: B,
    tlb: T,
    scrubber: Z,
    config: VmConfig,
    policy: RegionPolicy,
    quota: TableQuota,
    local_cpu: u8,
) -> Result<
    ProcessAddressSpace<'m, 'a, B, T, Z, R, A, H2N, SLOTS, TABLES, MAPS, REGIONS>,
    CreateFailure<ProcessFrameSource<'m, 'a, R, A, H2N, SLOTS>, B, T, Z, TABLES>,
>
where
    B: PageTableMemory,
    T: TlbInvalidator,
    Z: FrameScrubber,
{
    let frames = ProcessFrameSource::<R, A, H2N, SLOTS>::new(memory, process_id);
    AddressSpace::create(
        handle, frames, backend, tlb, scrubber, config, policy, quota, local_cpu,
    )
}

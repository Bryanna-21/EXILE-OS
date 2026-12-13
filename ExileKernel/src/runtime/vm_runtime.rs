//! Construction boundary joining H1/H2 ownership to E3/E4 process address spaces.
//!
//! The helper composes existing layers; it does not introduce another allocator,
//! page-table implementation, or CR3 path. The caller supplies the validated physical
//! page-table backend, TLB invalidator, and scrubber appropriate to its boot mapping.
use crate::{
    e3::vm::space::VmConfig,
    e3::vm::{backend::PageTableMemory, tlb::TlbInvalidator},
    e4::{
        tlb::ShootdownCallback, AddressSpace, CreateFailure, FrameScrubber, RegionPolicy,
        identity::SpaceHandle, table_allocator::TableQuota,
    },
    h2::H2Memory,
    u2::boot_adapter::VerifiedDirectMap,
};
use super::{
    direct_map_backend::U2DirectMapBackend,
    direct_map_scrubber::U2DirectMapScrubber,
    frame_ownership::ProcessFrameSource,
};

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

/// Constructs a process space using a synchronous remote shootdown callback.
/// Unlike the single-CPU factory, this path may safely acknowledge remote epochs
/// only after the callback reports that every active target flushed.
#[allow(clippy::too_many_arguments)]
pub fn create_process_address_space_with_shootdown<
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
    shootdown: ShootdownCallback,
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
    AddressSpace::create_with_shootdown(
        handle,
        frames,
        backend,
        tlb,
        scrubber,
        config,
        policy,
        quota,
        local_cpu,
        Some(shootdown),
    )
}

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

/// E4 address space wired to the verified U2 direct map for page-table and data access.
pub type U2ProcessAddressSpace<
    'm,
    'a,
    T,
    const R: usize,
    const A: usize,
    const H2N: usize,
    const SLOTS: usize,
    const TABLES: usize,
    const MAPS: usize,
    const REGIONS: usize,
> = ProcessAddressSpace<
    'm,
    'a,
    U2DirectMapBackend<TABLES>,
    T,
    U2DirectMapScrubber,
    R,
    A,
    H2N,
    SLOTS,
    TABLES,
    MAPS,
    REGIONS,
>;

/// Production U2/E4 construction with the C5 synchronous shootdown path.
///
/// # Safety
/// The direct-map proof must come from successful U2 activation. H2 leases and their
/// direct-map aliases must remain exclusive. C5's IPI routing, per-CPU state, and local
/// APIC must already be initialized, and the online CPU mask must remain stable for
/// the address space lifetime. This constructs an inactive root; it does not load CR3.
#[cfg(all(target_arch = "x86_64", not(test), euk_smp))]
#[allow(clippy::too_many_arguments)]
pub unsafe fn create_u2_process_address_space_smp<
    'm,
    'a,
    T,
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
    direct_map: VerifiedDirectMap,
    tlb: T,
    config: VmConfig,
    policy: RegionPolicy,
    quota: TableQuota,
    local_cpu: u8,
) -> Result<
    U2ProcessAddressSpace<'m, 'a, T, R, A, H2N, SLOTS, TABLES, MAPS, REGIONS>,
    CreateFailure<
        ProcessFrameSource<'m, 'a, R, A, H2N, SLOTS>,
        U2DirectMapBackend<TABLES>,
        T,
        U2DirectMapScrubber,
        TABLES,
    >,
>
where
    T: TlbInvalidator,
{
    // SAFETY: upheld by this function's caller contract and the U2 proof token.
    let backend = unsafe { U2DirectMapBackend::<TABLES>::new(direct_map) };
    // SAFETY: the same exclusive-frame and aliasing requirements apply to scrubbing.
    let scrubber = unsafe { U2DirectMapScrubber::new(direct_map) };
    let config = config.with_kernel_template_root(direct_map.kernel_root());
    create_process_address_space_with_shootdown(
        handle,
        memory,
        process_id,
        backend,
        tlb,
        scrubber,
        config,
        policy,
        quota,
        local_cpu,
        crate::e4::tlb::c5_shootdown_callback,
    )
}


/// Constructs an inactive process space with the production U2-backed page-table
/// backend and frame scrubber. H2 remains the sole authority for every frame lease.
///
/// # Safety
/// direct_map must come from a successful U2 Outcome on the current boot. The
/// caller must keep the H2 frame leases exclusive, prevent concurrent access through
/// direct-map aliases, and maintain the single-CPU limitation until real SMP shootdown
/// support is installed. This function does not load CR3 or activate the new root.
#[allow(clippy::too_many_arguments)]
pub unsafe fn create_u2_process_address_space<
    'm,
    'a,
    T,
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
    direct_map: VerifiedDirectMap,
    tlb: T,
    config: VmConfig,
    policy: RegionPolicy,
    quota: TableQuota,
    local_cpu: u8,
) -> Result<
    U2ProcessAddressSpace<'m, 'a, T, R, A, H2N, SLOTS, TABLES, MAPS, REGIONS>,
    CreateFailure<
        ProcessFrameSource<'m, 'a, R, A, H2N, SLOTS>,
        U2DirectMapBackend<TABLES>,
        T,
        U2DirectMapScrubber,
        TABLES,
    >,
>
where
    T: TlbInvalidator,
{
    // SAFETY: upheld by this function's caller contract and the U2 proof token.
    let backend = unsafe { U2DirectMapBackend::<TABLES>::new(direct_map) };
    // SAFETY: the same exclusive-frame and aliasing requirements apply to scrubbing.
    let scrubber = unsafe { U2DirectMapScrubber::new(direct_map) };
    let config = config.with_kernel_template_root(direct_map.kernel_root());
    create_process_address_space(
        handle, memory, process_id, backend, tlb, scrubber, config, policy, quota, local_cpu,
    )
}

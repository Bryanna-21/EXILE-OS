use super::activation::{ActivationError, ActivationState, DeviceActivation};
use super::bar::{decode_sized_bar, BarError};
use super::registry::{RegistryError, ResourceManager};
use crate::e2::device_id::DeviceId;
use crate::g2::mock::{MockDma, MockMapper};
use crate::g2::dma::{DmaBuffer, DmaDirection};
use crate::g2::mmio::{map_mmio, unmap_mmio, MmioRequest, MmioError};
use crate::g2::resource::{AddressSpace, ResourceOwner, ResourceRange};
use crate::dma::DmaConstraints;

fn owner(n:u64)->ResourceOwner { ResourceOwner(DeviceId::new(crate::e2::device_id::BusKind::Pci, 0, n as u32, 1).unwrap()) }

#[test]
fn bar_masks_validate_types_sizes_pairing_and_overflow() {
    let bar=decode_sized_bar(0,0x8000_0008,None,0xffff_f008,None).unwrap().unwrap();
    assert_eq!(bar.size,0x1000);
    assert!(bar.info.prefetchable);
    let wide=decode_sized_bar(2,0x0000_0004,Some(1),0xffff_f004,Some(u32::MAX)).unwrap().unwrap();
    assert_eq!(wide.info.base,0x1_0000_0000);
    assert_eq!(decode_sized_bar(0,4,None,0xffff_f004,None),Err(BarError::MissingUpperDword));
    assert!(decode_sized_bar(0,6,None,0xffff_f000,None).is_err());
    assert!(decode_sized_bar(0,u32::MAX,None,0,None).is_err());
}

#[test]
fn resource_ranges_reject_overflow_and_port_out_of_range() {
    assert_eq!(ResourceRange::new(AddressSpace::Mmio,u64::MAX-2,8),Err(super::resource::ResourceError::Overflow));
    assert!(ResourceRange::new(AddressSpace::IoPort,0xfff0,0x20).is_err());
    assert!(ResourceRange::new(AddressSpace::Mmio,0x1000,0x1000).unwrap().overlaps(ResourceRange::new(AddressSpace::Mmio,0x1800,0x1000).unwrap()));
}

#[test]
fn registry_batch_is_atomic_and_ownership_is_generation_checked() {
    let mut m=ResourceManager::<2>::new();
    let a=ResourceRange::new(AddressSpace::Mmio,0x1000,0x1000).unwrap();
    let b=ResourceRange::new(AddressSpace::Mmio,0x1800,0x1000).unwrap();
    assert!(m.reserve_batch(owner(1),[Some(a),Some(b)]).is_err());
    assert_eq!(m.len(),0);
    let lease=m.reserve(owner(1),a).unwrap();
    assert_eq!(m.reserve(owner(2),a),Err(RegistryError::Conflict));
    m.release(lease).unwrap();
    assert_eq!(m.release(lease),Err(RegistryError::StaleLease));
}

#[test]
fn mmio_mapping_validates_and_rolls_back_partial_pages() {
    let resource=ResourceRange::new(AddressSpace::Mmio,0x8000,0x4000).unwrap();
    let mut resources=ResourceManager::<2>::new();
    let lease=resources.reserve(owner(7),resource).unwrap();
    let mut map=MmioRequest{physical:0x8800,virtual_base:0xffff_9000_0000_0000,length:0x1800}.validate(lease).unwrap();
    assert_eq!(map.mapped_physical(),0x8000);
    assert_eq!(map.mapped_length(),0x2000);
    let mut mapper=MockMapper{fail_at:Some(1),..MockMapper::default()};
    assert_eq!(map_mmio(&mut mapper,&mut map),Err(MmioError::Backend));
    assert_eq!(map.mapped_pages(),0);
    assert!(!map.is_mapped());
    assert!(mapper.mapped.iter().all(Option::is_none));
}

#[test]
fn mmio_rollback_failure_is_tracked_and_retryable() {
    let resource=ResourceRange::new(AddressSpace::Mmio,0x8000,0x4000).unwrap();
    let mut resources=ResourceManager::<2>::new();
    let lease=resources.reserve(owner(8),resource).unwrap();
    let mut mapping=MmioRequest{physical:0x8000,virtual_base:0xffff_9000_0000_1000,length:0x2000}.validate(lease).unwrap();
    let mut mapper=MockMapper{fail_at:Some(1),fail_unmap:true,..MockMapper::default()};
    assert_eq!(map_mmio(&mut mapper,&mut mapping),Err(MmioError::RollbackFailed{remaining_pages:1}));
    assert_eq!(mapping.mapped_pages(),1);
    assert!(mapping.is_mapped());
    mapper.fail_unmap=false;
    assert_eq!(unmap_mmio(&mut mapper,&mut mapping),Ok(()));
    assert_eq!(mapping.mapped_pages(),0);
    assert!(mapper.mapped.iter().all(Option::is_none));
}

#[test]
fn mmio_mapping_rejects_double_map_and_unmap_failure_can_retry() {
    let resource=ResourceRange::new(AddressSpace::Mmio,0x8000,0x4000).unwrap();
    let mut resources=ResourceManager::<2>::new();
    let lease=resources.reserve(owner(9),resource).unwrap();
    let mut mapping=MmioRequest{physical:0x8000,virtual_base:0xffff_9000_0000_2000,length:0x2000}.validate(lease).unwrap();
    let mut mapper=MockMapper::default();
    map_mmio(&mut mapper,&mut mapping).unwrap();
    assert_eq!(mapping.mapped_pages(),2);
    let calls=mapper.calls;
    assert_eq!(map_mmio(&mut mapper,&mut mapping),Err(MmioError::AlreadyMapped));
    assert_eq!(mapper.calls,calls);
    mapper.fail_unmap=true;
    assert_eq!(unmap_mmio(&mut mapper,&mut mapping),Err(MmioError::PartialUnmap{first_remaining_page:1}));
    assert_eq!(mapping.mapped_pages(),2);
    mapper.fail_unmap=false;
    unmap_mmio(&mut mapper,&mut mapping).unwrap();
    assert_eq!(mapping.mapped_pages(),0);
    assert!(mapper.mapped.iter().all(Option::is_none));
    assert_eq!(unmap_mmio(&mut mapper,&mut mapping),Err(MmioError::NotMapped));
}

#[test]
fn dma_separates_cpu_and_device_addresses_and_releases_once() {
    let c=DmaConstraints{alignment:4096,max_address:0xffff_ffff,boundary:65536};
    let mut backend=MockDma{next_cpu:0x1000,next_device:0x9000,..MockDma::default()};
    let mut buffer=DmaBuffer::allocate(&mut backend,4096,c,DmaDirection::Bidirectional).unwrap();
    assert_ne!(buffer.cpu_physical(),buffer.device_address());
    assert_eq!(backend.zeroed,1);
    buffer.release(&mut backend).unwrap();
    assert_eq!(backend.released,1);
    assert_eq!(buffer.release(&mut backend),Err(super::dma::DmaBufferError::NotOwned));
}

#[test]
fn activation_requires_order_and_never_authorizes_bus_mastering() {
    let mut a=DeviceActivation::discovered();
    assert_eq!(a.activate(),Err(ActivationError::InvalidTransition));
    a.inspected(true).unwrap();a.reserved().unwrap();a.mapped().unwrap();a.prepared(true).unwrap();a.activate().unwrap();
    assert_eq!(a.authorize_bus_master(),Err(ActivationError::BusMasterDenied));
    assert!(!a.bus_master_enabled());
    a.release().unwrap();
    assert_eq!(a.state(),ActivationState::Released);
}


#[test]
fn resource_capacity_and_dma_failure_paths_preserve_ownership() {
    let mut manager=ResourceManager::<1>::new();
    let first=ResourceRange::new(AddressSpace::IoPort,0x100,0x10).unwrap();
    let second=ResourceRange::new(AddressSpace::IoPort,0x200,0x10).unwrap();
    let lease=manager.reserve(owner(3),first).unwrap();
    assert_eq!(manager.reserve(owner(4),second),Err(RegistryError::Full));
    manager.release(lease).unwrap();

    let c=DmaConstraints{alignment:4096,max_address:0xffff_ffff,boundary:65536};
    let mut no_memory=MockDma{fail_allocate:true,..MockDma::default()};
    assert_eq!(DmaBuffer::allocate(&mut no_memory,4096,c,DmaDirection::ToDevice),Err(super::dma::DmaBufferError::Backend));

    let mut bad_device=MockDma{next_cpu:0x1000,next_device:0x9000,misalign_device:true,..MockDma::default()};
    assert_eq!(DmaBuffer::allocate(&mut bad_device,4096,c,DmaDirection::ToDevice),Err(super::dma::DmaBufferError::Constraints(crate::dma::DmaError::Unaligned)));
    assert_eq!(bad_device.released,1);

    let boundary=DmaConstraints{alignment:4096,max_address:0xffff_ffff,boundary:4096};
    let mut crossing=MockDma{next_cpu:0x1000,next_device:0x9000,..MockDma::default()};
    assert_eq!(DmaBuffer::allocate(&mut crossing,8192,boundary,DmaDirection::FromDevice),Err(super::dma::DmaBufferError::Constraints(crate::dma::DmaError::BoundaryCrossed)));
    assert_eq!(crossing.released,1);

    let mut zero_failure=MockDma{next_cpu:0x1000,next_device:0x9000,fail_zero:true,..MockDma::default()};
    assert_eq!(DmaBuffer::allocate(&mut zero_failure,4096,c,DmaDirection::Bidirectional),Err(super::dma::DmaBufferError::ZeroingFailed));
    assert_eq!(zero_failure.released,1);

    let mut release_failure=MockDma{next_cpu:0x1000,next_device:0x9000,..MockDma::default()};
    let mut buffer=DmaBuffer::allocate(&mut release_failure,4096,c,DmaDirection::ToDevice).unwrap();
    release_failure.fail_release=true;
    assert_eq!(buffer.release(&mut release_failure),Err(super::dma::DmaBufferError::Backend));
    assert!(buffer.is_owned());
    release_failure.fail_release=false;
    buffer.release(&mut release_failure).unwrap();

    // The whole allocation is exposed by DmaBuffer::length(), so an oversized
    // backend allocation must be checked in full, not just for requested bytes.
    let mut oversized=MockDma{next_cpu:0x1000,next_device:0x9000,extra_length:4096,..MockDma::default()};
    let one_page_boundary=DmaConstraints{alignment:4096,max_address:0xffff_ffff,boundary:4096};
    assert_eq!(
        DmaBuffer::allocate(&mut oversized,4096,one_page_boundary,DmaDirection::ToDevice),
        Err(super::dma::DmaBufferError::Constraints(crate::dma::DmaError::BoundaryCrossed))
    );
    assert_eq!(oversized.released,1);
}

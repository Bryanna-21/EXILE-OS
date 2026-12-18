use super::*;
use crate::e2::device_id::{BusKind, DeviceId};
struct Catalog(DeviceId);
impl identity::DeviceAuthority for Catalog {
    fn is_registered(&self, device: DeviceId) -> bool {
        self.0 == device
    }
}
fn device() -> DeviceId {
    DeviceId::new(BusKind::Pci, 0, 0x100, 1).unwrap()
}
fn holder() -> identity::HolderId {
    identity::HolderId::new(7).unwrap()
}
fn request(mode: request::DeliveryMode, vectors: u8) -> request::InterruptRequest {
    request::InterruptRequest {
        device: device(),
        holder: holder(),
        mode,
        vectors,
    }
}
#[test]
fn msi_requires_power_of_two_count() {
    assert_eq!(
        planner::validate(request(request::DeliveryMode::Msi, 3)),
        Err(error::J1Error::InvalidMsiCount)
    );
}
#[test]
fn msix_accepts_bounded_non_power_of_two_count() {
    assert!(planner::validate(request(request::DeliveryMode::Msix, 3)).is_ok());
}
#[test]
fn zero_and_oversized_requests_are_rejected() {
    assert_eq!(
        planner::validate(request(request::DeliveryMode::Msix, 0)),
        Err(error::J1Error::InvalidVectorCount)
    );
    assert_eq!(
        planner::validate(request(request::DeliveryMode::Msix, 33)),
        Err(error::J1Error::InvalidVectorCount)
    );
}
#[test]
fn allocation_binds_vectors_to_registered_device_and_holder() {
    let catalog = Catalog(device());
    let mut registry = registry::InterruptRegistry::<8, 16>::new(11).unwrap();
    let handle = registry
        .reserve(request(request::DeliveryMode::Msi, 4), &catalog)
        .unwrap();
    assert_eq!(registry.vector_count(), 4);
    assert_eq!(registry.active_for_device(device()), 1);
    assert_eq!(registry.audit().active, 1);
    registry.release(&handle, holder()).unwrap();
    assert_eq!(registry.vector_count(), 0);
    assert_eq!(registry.live(), 0);
}
#[test]
fn unknown_device_cannot_reserve_vectors() {
    let catalog = Catalog(device());
    let mut registry = registry::InterruptRegistry::<4, 8>::new(12).unwrap();
    let other = DeviceId::new(BusKind::Pci, 0, 0x101, 1).unwrap();
    let req = request::InterruptRequest {
        device: other,
        ..request(request::DeliveryMode::Msix, 1)
    };
    assert_eq!(
        registry.reserve(req, &catalog).err(),
        Some(error::J1Error::UnknownDevice)
    );
    assert_eq!(registry.vector_count(), 0);
}
#[test]
fn wrong_holder_cannot_release() {
    let catalog = Catalog(device());
    let mut registry = registry::InterruptRegistry::<4, 8>::new(13).unwrap();
    let handle = registry
        .reserve(request(request::DeliveryMode::Msix, 1), &catalog)
        .unwrap();
    let wrong = identity::HolderId::new(8).unwrap();
    assert_eq!(
        registry.release(&handle, wrong),
        Err(error::J1Error::WrongHolder)
    );
    assert_eq!(registry.vector_count(), 1);
}
#[test]
fn foreign_registry_rejects_handle() {
    let catalog = Catalog(device());
    let mut first = registry::InterruptRegistry::<4, 8>::new(14).unwrap();
    let mut second = registry::InterruptRegistry::<4, 8>::new(15).unwrap();
    let handle = first
        .reserve(request(request::DeliveryMode::Msix, 1), &catalog)
        .unwrap();
    assert_eq!(
        second.release(&handle, holder()),
        Err(error::J1Error::ForeignHandle)
    );
    first.release(&handle, holder()).unwrap();
}
#[test]
fn stale_handle_is_rejected_after_release() {
    let catalog = Catalog(device());
    let mut registry = registry::InterruptRegistry::<4, 8>::new(16).unwrap();
    let handle = registry
        .reserve(request(request::DeliveryMode::Msix, 1), &catalog)
        .unwrap();
    registry.release(&handle, holder()).unwrap();
    assert_eq!(
        registry.begin_release(&handle, holder()),
        Err(error::J1Error::StaleHandle)
    );
}
#[test]
fn vector_pool_exhaustion_rolls_back_partial_allocation() {
    let catalog = Catalog(device());
    let mut registry = registry::InterruptRegistry::<4, 2>::new(17).unwrap();
    assert_eq!(
        registry
            .reserve(request(request::DeliveryMode::Msix, 3), &catalog)
            .err(),
        Some(error::J1Error::VectorPoolExhausted)
    );
    assert_eq!(registry.vector_count(), 0);
    assert_eq!(registry.live(), 0);
}
#[test]
fn audit_is_clean_after_allocation_and_release() {
    let catalog = Catalog(device());
    let mut registry = registry::InterruptRegistry::<4, 8>::new(18).unwrap();
    let handle = registry
        .reserve(request(request::DeliveryMode::Msix, 2), &catalog)
        .unwrap();
    assert!(registry.audit().is_clean());
    registry.release(&handle, holder()).unwrap();
    assert!(registry.audit().is_clean());
}
#[test]
fn recovery_is_explicit_when_no_obligations_exist() {
    let mut registry = registry::InterruptRegistry::<4, 8>::new(19).unwrap();
    let report = registry.recover_pending();
    assert_eq!(report.attempted, 0);
    assert_eq!(report.remaining, 0);
}

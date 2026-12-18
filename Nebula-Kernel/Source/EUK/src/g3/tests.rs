use super::*;
use crate::g3::{
    bdf::Bdf,
    capability,
    device::PciDevice,
    driver::{DeviceKey, DriverDescriptor, PciId},
    interrupt::VectorPool,
    matching,
    policy::{self, Operation},
};
use crate::g3::mock::MockConfig;
use crate::e2::device_id::{BusKind, DeviceId};
use crate::g2::resource::{AddressSpace, ResourceRange};

fn endpoint_key(bdf: Bdf) -> DeviceKey {
    DeviceKey {
        bdf,
        vendor: 0x1234,
        device: 0x5678,
        subvendor: 0xabcd,
        subdevice: 0xef01,
        class: 1,
        subclass: 2,
        prog_if: 3,
    }
}

fn exact_driver() -> DriverDescriptor {
    DriverDescriptor {
        id: 7,
        name: "test-driver",
        priority: 10,
        match_id: PciId {
            vendor: 0x1234,
            device: 0x5678,
            subvendor: 0xabcd,
            subdevice: 0xef01,
            class: Some(1),
            subclass: Some(2),
            prog_if: Some(3),
        },
    }
}

fn device(bdf: Bdf) -> PciDevice {
    PciDevice { key: endpoint_key(bdf), header_type: 0, multifunction: false }
}

#[test]
fn bdf_rejects_invalid_and_encodes() {
    assert!(Bdf::new(0, 1, 32, 0).is_err());
    assert!(Bdf::new(0, 1, 1, 8).is_err());
    let bdf = Bdf::new(0, 2, 3, 1).unwrap();
    assert_eq!(bdf.config_address(0x10).unwrap(), 0x8002_1910);
    assert_eq!(bdf.config_address(0x101), Err(Error::InvalidOffset));
    assert_eq!(Bdf::new(1, 0, 0, 0).unwrap().config_address(0), Err(Error::InvalidBdf));
}

#[test]
fn capability_walk_is_bounded_and_detects_cycle() {
    let bdf = Bdf::new(0, 0, 0, 0).unwrap();
    let mut config = MockConfig::new();
    config.set32(bdf, 0x04, 1 << 20);
    config.set32(bdf, 0x34, 0x40);
    config.set32(bdf, 0x40, 0x4805);
    config.set32(bdf, 0x48, 0x0011);
    let list = capability::discover(&mut config, bdf).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list.find(5).unwrap().offset, 0x40);

    let mut cyclic = MockConfig::new();
    cyclic.set32(bdf, 0x04, 1 << 20);
    cyclic.set32(bdf, 0x34, 0x40);
    cyclic.set32(bdf, 0x40, 0x4005);
    assert_eq!(capability::discover(&mut cyclic, bdf), Err(Error::CapabilityCycle));
}

#[test]
fn capability_list_allows_repeated_vendor_specific_ids() {
    let bdf = Bdf::new(0, 0, 0, 0).unwrap();
    let mut config = MockConfig::new();
    config.set32(bdf, 0x04, 1 << 20);
    config.set32(bdf, 0x34, 0x40);
    config.set32(bdf, 0x40, 0x4809);
    config.set32(bdf, 0x48, 0x0009);
    let list = capability::discover(&mut config, bdf).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list.find(9).unwrap().offset, 0x40);

    let mut duplicate_standard = MockConfig::new();
    duplicate_standard.set32(bdf, 0x04, 1 << 20);
    duplicate_standard.set32(bdf, 0x34, 0x40);
    duplicate_standard.set32(bdf, 0x40, 0x4805);
    duplicate_standard.set32(bdf, 0x48, 0x0005);
    assert_eq!(
        capability::discover(&mut duplicate_standard, bdf),
        Err(Error::DuplicateCapability)
    );
}

#[test]
fn cardbus_uses_its_capability_pointer_register() {
    let bdf = Bdf::new(0, 0, 0, 0).unwrap();
    let mut config = MockConfig::new();
    config.set32(bdf, 0x0c, 2 << 16); // header type 2 at byte 0x0e
    config.set32(bdf, 0x04, 1 << 20);
    config.set32(bdf, 0x14, 0x40);
    config.set32(bdf, 0x40, 0x0005);
    let list = capability::discover(&mut config, bdf).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list.get(0).unwrap().id, 5);
}

#[test]
fn scan_builds_a_valid_endpoint_identity() {
    let bdf = Bdf::new(0, 0, 1, 0).unwrap();
    let mut config = MockConfig::new();
    config.set32(bdf, 0x00, 0x5678_1234);
    config.set32(bdf, 0x08, 0x0102_0304);
    config.set32(bdf, 0x0c, 0);
    config.set32(bdf, 0x2c, 0xabcd_ef01);
    let found = scan::scan_function(&mut config, bdf).unwrap().unwrap();
    assert_eq!(found.device.key.vendor, 0x1234);
    assert_eq!(found.device.key.device, 0x5678);
    assert_eq!(found.device.key.class, 1);
    assert_eq!(found.device.key.subclass, 2);
    assert_eq!(found.device.key.prog_if, 3);
    assert_eq!(found.device.key.subvendor, 0xef01);
    assert_eq!(found.device.key.subdevice, 0xabcd);
    assert!(found.capabilities.is_empty());
}

#[test]
fn matching_prefers_specific_then_priority() {
    let key = endpoint_key(Bdf::new(0, 0, 1, 0).unwrap());
    let wildcard = DriverDescriptor {
        id: 2,
        name: "wild",
        priority: 99,
        match_id: PciId {
            vendor: u16::MAX,
            device: u16::MAX,
            subvendor: u16::MAX,
            subdevice: u16::MAX,
            class: None,
            subclass: None,
            prog_if: None,
        },
    };
    let exact = exact_driver();
    let drivers = [Some(wildcard), Some(exact)];
    assert_eq!(matching::choose(&drivers, key).unwrap().id, 7);
}

#[test]
fn registry_rejects_duplicate_ids_and_unregisters_safely() {
    let mut registry = registry::DriverRegistry::<1>::new();
    let driver = exact_driver();
    registry.register(driver).unwrap();
    assert_eq!(registry.register(driver), Err(Error::DuplicateDriver));
    assert_eq!(registry.unregister(driver.id).unwrap(), driver);
    assert!(registry.is_empty());
    assert_eq!(registry.unregister(driver.id), Err(Error::NoMatchingDriver));
}

#[test]
fn metadata_binding_is_transactional_and_requires_a_match() {
    let bdf = Bdf::new(0, 0, 1, 0).unwrap();
    let id = DeviceId::new(BusKind::Pci, 0, bdf.packed(), 1).unwrap();
    let range = ResourceRange::new(AddressSpace::Mmio, 0x1000, 0x1000).unwrap();
    let mut ranges = [None; 6];
    ranges[0] = Some(range);
    let mut manager = crate::g2::registry::ResourceManager::<4>::new();

    let mut binding = binding::prepare(&mut manager, device(bdf), exact_driver(), id, ranges).unwrap();
    assert_eq!(binding.lifecycle.state(), lifecycle::State::Bound);
    assert_eq!(manager.len(), 1);
    binding::release(&mut manager, &mut binding).unwrap();
    assert_eq!(binding.lifecycle.state(), lifecycle::State::Released);
    assert_eq!(manager.len(), 0);

    let mut mismatched = exact_driver();
    mismatched.match_id.vendor = 0x9999;
    assert_eq!(
        binding::prepare(&mut manager, device(bdf), mismatched, id, ranges),
        Err(Error::NoMatchingDriver)
    );
    assert_eq!(manager.len(), 0);
}

#[test]
fn vector_leases_are_generation_checked() {
    let mut pool = VectorPool::<2>::new();
    let lease = pool.allocate(1).unwrap();
    assert!(pool.owns(lease));
    pool.release(lease).unwrap();
    assert!(!pool.owns(lease));
    assert_eq!(pool.release(lease), Err(Error::StaleLease));
}

#[test]
fn hardware_activation_is_denied() {
    assert!(policy::authorize(Operation::ReadConfig).is_ok());
    for operation in [
        Operation::WriteConfig,
        Operation::EnableBusMaster,
        Operation::MapMmio,
        Operation::PortIo,
        Operation::ProgramMsi,
        Operation::StartDriver,
        Operation::SubmitDma,
    ] {
        assert_eq!(policy::authorize(operation), Err(Error::PolicyDenied));
    }
    assert!(!policy::bus_master_permitted());
    assert!(!policy::device_start_permitted());
}

#[test]
fn msi_decode_checks_id_and_reports_metadata_only() {
    let bdf = Bdf::new(0, 0, 0, 0).unwrap();
    let mut config = MockConfig::new();
    config.set32(bdf, 0x40, 0x0080_0005);
    let info = msi::decode(&mut config, bdf, 0x40).unwrap();
    assert!(info.is_64bit);
    assert_eq!(info.max_vectors, 1);
    assert_eq!(info.configured_vectors, 1);
    assert!(!info.enabled);

    config.set32(bdf, 0x40, 0x000c_0005); // reserved MMC encoding
    assert_eq!(msi::decode(&mut config, bdf, 0x40), Err(Error::MalformedMsi));

    config.set32(bdf, 0x40, 0x0080_0011);
    assert_eq!(msi::decode(&mut config, bdf, 0x40), Err(Error::MissingCapability));
}

#[test]
fn msix_geometry_must_fit_a_sized_memory_bar_and_not_overlap() {
    use crate::g2::{bar::BarResource, resource::ResourceRange};
    use crate::pci::{BarInfo, BarKind};

    let bdf = Bdf::new(0, 0, 0, 0).unwrap();
    let mut config = MockConfig::new();
    config.set32(bdf, 0x40, 0x0003_0011);
    config.set32(bdf, 0x44, 0x21);
    config.set32(bdf, 0x48, 0x81);
    let info = msix::decode(&mut config, bdf, 0x40).unwrap();
    assert_eq!(info.table_size, 4);

    let range = ResourceRange::new(AddressSpace::Mmio, 0x1000, 0x1000).unwrap();
    let bar = BarResource {
        index: 1,
        info: BarInfo { base: 0x1000, kind: BarKind::Memory32, prefetchable: false },
        size: 0x1000,
        range,
    };
    let mut bars = [None; 6];
    bars[1] = Some(bar);
    let (table, pba) = msix::regions(info, &bars).unwrap();
    assert_eq!(table.length, 64);
    assert_eq!(pba.length, 8);

    let overlapping = msix::MsixInfo { pba_offset: 0x40, ..info };
    assert_eq!(msix::regions(overlapping, &bars), Err(Error::GeometryOverlap));

    let outside = msix::MsixInfo { table_offset: 0xff0, ..info };
    assert_eq!(msix::regions(outside, &bars), Err(Error::GeometryOutsideBar));
}

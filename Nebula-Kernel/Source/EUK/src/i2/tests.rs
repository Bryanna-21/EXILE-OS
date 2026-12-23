use super::policy::HardwareGate;
use super::*;
use crate::e2::device_id::{BusKind, DeviceId};
use crate::i1::types::HolderId;
use crate::irq::{HandlerResult, IrqTable};

fn dev() -> DeviceId {
    DeviceId::new(BusKind::Pci, 0, 1, 1).unwrap()
}
fn holder() -> HolderId {
    HolderId::new(7).unwrap()
}
fn hit(_: u8, _: usize) -> HandlerResult {
    HandlerResult::Handled
}

#[test]
fn allocator_starts_in_dynamic_range() {
    let mut a = vector_allocator::VectorAllocator::new();
    assert_eq!(a.allocate(), Ok(0x30));
}
#[test]
fn allocator_exhaustion_is_reported() {
    let mut a = vector_allocator::VectorAllocator::new();
    for _ in 0..192 {
        a.allocate().unwrap();
    }
    assert_eq!(a.allocate(), Err(error::I2Error::VectorExhausted));
}
#[test]
fn allocator_rejects_exception_vectors() {
    let mut a = vector_allocator::VectorAllocator::new();
    assert_eq!(a.reserve(14), Err(error::I2Error::VectorUnavailable));
}
#[test]
fn allocator_rejects_duplicate_reservation() {
    let mut a = vector_allocator::VectorAllocator::new();
    a.reserve(0x40).unwrap();
    assert_eq!(a.reserve(0x40), Err(error::I2Error::VectorUnavailable));
}
#[test]
fn allocator_releases_exactly_once() {
    let mut a = vector_allocator::VectorAllocator::new();
    a.reserve(0x41).unwrap();
    a.release(0x41).unwrap();
    assert_eq!(a.release(0x41), Err(error::I2Error::VectorUnavailable));
}
#[test]
fn affinity_rejects_empty_mask() {
    assert_eq!(
        affinity::Affinity::from_mask(0),
        Err(error::I2Error::InvalidAffinity)
    );
}
#[test]
fn cpu_selection_skips_offline_cpu() {
    let mut c = destination::CpuMap::new();
    c.insert(destination::Cpu {
        logical: 0,
        apic_id: 4,
        online: false,
    })
    .unwrap();
    c.insert(destination::Cpu {
        logical: 1,
        apic_id: 9,
        online: true,
    })
    .unwrap();
    let a = affinity::Affinity::from_mask(3).unwrap();
    assert_eq!(c.select(a).unwrap().apic_id, 9);
}
#[test]
fn cpu_selection_rejects_no_online_candidate() {
    let c = destination::CpuMap::new();
    assert_eq!(
        c.select(affinity::Affinity::single(0).unwrap()),
        Err(error::I2Error::NoCpuAvailable)
    );
}
#[test]
fn descriptor_rejects_legacy_irq_out_of_range() {
    assert_eq!(
        descriptor::InterruptDescriptor::new(
            source::InterruptSource::Legacy { irq: 16 },
            trigger::LineMode::EDGE_HIGH,
            affinity::Affinity::single(0).unwrap(),
            None
        ),
        Err(error::I2Error::InvalidDescriptor)
    );
}
#[test]
fn descriptor_rejects_msi_level_trigger() {
    assert_eq!(
        descriptor::InterruptDescriptor::new(
            source::InterruptSource::Msi { device: dev() },
            trigger::LineMode::LEVEL_HIGH,
            affinity::Affinity::single(0).unwrap(),
            Some(dev())
        ),
        Err(error::I2Error::InvalidDescriptor)
    );
}
#[test]
fn descriptor_rejects_device_mismatch() {
    let other = DeviceId::new(BusKind::Pci, 0, 2, 1).unwrap();
    assert_eq!(
        descriptor::InterruptDescriptor::new(
            source::InterruptSource::Msi { device: dev() },
            trigger::LineMode::EDGE_HIGH,
            affinity::Affinity::single(0).unwrap(),
            Some(other)
        ),
        Err(error::I2Error::DeviceMismatch)
    );
}
#[test]
fn generation_never_wraps() {
    let g = generation::Generation::new(u32::MAX);
    assert_eq!(g.next(), Err(error::I2Error::GenerationExhausted));
}
#[test]
fn routing_table_rejects_stale_handle() {
    let mut t = routing_table::RoutingTable::<2>::new();
    let d = descriptor::InterruptDescriptor::new(
        source::InterruptSource::Gsi { gsi: 4 },
        trigger::LineMode::LEVEL_LOW,
        affinity::Affinity::single(0).unwrap(),
        None,
    )
    .unwrap();
    let r = route::RouteRecord {
        descriptor: d,
        vector: 0x30,
        destination: destination::Destination { cpu: 0, apic_id: 1 },
        plan: controller::RoutePlan::IoApic {
            gsi: 4,
            lo: 0x30,
            hi: 0,
        },
        state: route::RouteState::Planned,
    };
    let h = t.insert(r).unwrap();
    t.remove(h).unwrap();
    assert_eq!(t.get(h).err(), Some(error::I2Error::StaleRoute));
}
#[test]
fn routing_table_refuses_active_route_removal_without_losing_it() {
    let mut t = routing_table::RoutingTable::<1>::new();
    let d = descriptor::InterruptDescriptor::new(
        source::InterruptSource::Gsi { gsi: 4 },
        trigger::LineMode::LEVEL_LOW,
        affinity::Affinity::single(0).unwrap(),
        None,
    )
    .unwrap();
    let r = route::RouteRecord {
        descriptor: d,
        vector: 0x30,
        destination: destination::Destination { cpu: 0, apic_id: 1 },
        plan: controller::RoutePlan::IoApic {
            gsi: 4,
            lo: 0x30,
            hi: 0,
        },
        state: route::RouteState::Active,
    };
    let h = t.insert(r).unwrap();
    assert_eq!(t.remove(h).err(), Some(error::I2Error::RouteBusy));
    assert_eq!(t.len(), 1);
}
#[test]
fn pic_cascade_is_not_claimable() {
    assert_eq!(pic::validate_irq(2), Err(error::I2Error::InvalidSource));
}
#[test]
fn pic_validates_irq_bounds() {
    assert!(pic::validate_irq(15).is_ok());
    assert!(pic::validate_irq(16).is_err());
}
#[test]
fn ioapic_rejects_invalid_address() {
    let i = io_apic::IoApicInfo {
        id: 0,
        physical_address: 0xfee00000,
        gsi_base: 0,
        redirection_entries: 24,
    };
    assert_eq!(i.validate(), Ok(()));
    let bad = io_apic::IoApicInfo {
        physical_address: 0,
        ..i
    };
    assert!(bad.validate().is_err());
}
#[test]
fn eoi_spurious_irq15_is_master_only() {
    assert_eq!(
        eoi::policy_for(15, true),
        eoi::EoiPolicy::SpuriousMasterOnly
    );
}
#[test]
fn eoi_real_irq_is_normal() {
    assert_eq!(eoi::policy_for(7, false), eoi::EoiPolicy::Normal);
}
#[test]
fn recovery_attempts_are_bounded_by_integer_width() {
    let h = route::RouteHandle {
        slot: 0,
        generation: 1,
    };
    let mut r = recovery::RecoveryRecord {
        route: h,
        state: recovery::RecoveryState::Failed,
        attempts: u16::MAX,
    };
    assert_eq!(r.retry(), Err(error::I2Error::GenerationExhausted));
}
#[test]
fn g3_gate_permits_planning_but_not_programming() {
    assert!(policy::G3Gate.permit(policy::HwOp::PlanInterrupt));
    assert!(!policy::G3Gate.permit(policy::HwOp::ApicMmio));
    assert!(!policy::G3Gate.permit(policy::HwOp::PicProgram));
    assert!(!policy::G3Gate.permit(policy::HwOp::MessageProgram));
    assert_eq!(policy::authorize_planning(), Ok(()));
}
#[test]
fn manager_creates_a_planned_route_without_hardware_activation() {
    struct Dir;
    impl ownership::DeviceDirectory for Dir {
        fn knows(&self, d: DeviceId) -> bool {
            d == dev()
        }
    }
    struct Backend;
    impl controller::ControllerBackend for Backend {
        fn kind(&self) -> controller::ControllerKind {
            controller::ControllerKind::IoApic
        }
        fn capabilities(&self) -> controller::Capabilities {
            controller::Capabilities::ROUTE.union(controller::Capabilities::AFFINITY)
        }
        fn plan(&self, r: &controller::RouteRequest) -> error::Result<controller::RoutePlan> {
            Ok(controller::RoutePlan::IoApic {
                gsi: match r.source {
                    source::InterruptSource::Gsi { gsi } => gsi,
                    _ => 0,
                },
                lo: r.vector.raw() as u32,
                hi: r.destination.apic_id,
            })
        }
        fn apply(
            &mut self,
            _: &controller::RoutePlan,
            _: &policy::HardwareAuthorization,
        ) -> error::Result<()> {
            Ok(())
        }
        fn clear(
            &mut self,
            _: &controller::RoutePlan,
            _: &policy::HardwareAuthorization,
        ) -> error::Result<()> {
            Ok(())
        }
    }
    let mut cpus = destination::CpuMap::new();
    cpus.insert(destination::Cpu {
        logical: 0,
        apic_id: 1,
        online: true,
    })
    .unwrap();
    let irqs = IrqTable::new();
    let mut m = manager::InterruptManager::new(
        &irqs,
        cpus,
        manager::ManagerConfig {
            vector_count: 8,
            io_apic_present: true,
            allow_message_signalled: false,
        },
    );
    let d = descriptor::InterruptDescriptor::new(
        source::InterruptSource::Gsi { gsi: 9 },
        trigger::LineMode::LEVEL_LOW,
        affinity::Affinity::single(0).unwrap(),
        Some(dev()),
    )
    .unwrap();
    let h = m.create_route(&Dir, &Backend, holder(), d).unwrap();
    assert_eq!(m.route(&h).unwrap().state(), route::RouteState::Planned);
    assert!(m.audit().is_clean());
}
#[test]
fn manager_hardware_activation_is_denied_by_production_gate() {
    struct Dir;
    impl ownership::DeviceDirectory for Dir {
        fn knows(&self, d: DeviceId) -> bool {
            d == dev()
        }
    }
    struct Backend;
    impl controller::ControllerBackend for Backend {
        fn kind(&self) -> controller::ControllerKind {
            controller::ControllerKind::IoApic
        }
        fn capabilities(&self) -> controller::Capabilities {
            controller::Capabilities::ROUTE.union(controller::Capabilities::AFFINITY)
        }
        fn plan(&self, r: &controller::RouteRequest) -> error::Result<controller::RoutePlan> {
            Ok(controller::RoutePlan::IoApic {
                gsi: 1,
                lo: r.vector.raw() as u32,
                hi: 0,
            })
        }
        fn apply(
            &mut self,
            _: &controller::RoutePlan,
            _: &policy::HardwareAuthorization,
        ) -> error::Result<()> {
            Ok(())
        }
        fn clear(
            &mut self,
            _: &controller::RoutePlan,
            _: &policy::HardwareAuthorization,
        ) -> error::Result<()> {
            Ok(())
        }
    }
    let mut cpus = destination::CpuMap::new();
    cpus.insert(destination::Cpu {
        logical: 0,
        apic_id: 1,
        online: true,
    })
    .unwrap();
    let irqs = IrqTable::new();
    let mut m = manager::InterruptManager::new(
        &irqs,
        cpus,
        manager::ManagerConfig {
            vector_count: 8,
            io_apic_present: true,
            allow_message_signalled: false,
        },
    );
    let d = descriptor::InterruptDescriptor::new(
        source::InterruptSource::Gsi { gsi: 1 },
        trigger::LineMode::EDGE_HIGH,
        affinity::Affinity::single(0).unwrap(),
        Some(dev()),
    )
    .unwrap();
    let h = m.create_route(&Dir, &Backend, holder(), d).unwrap();
    m.register_route_handler(&h, hit, 0).unwrap();
    assert_eq!(
        m.activate_route(&h, &mut Backend, &policy::G3Gate),
        Err(error::I2Error::PolicyDenied)
    );
}

struct TestDir;
impl ownership::DeviceDirectory for TestDir {
    fn knows(&self, device: DeviceId) -> bool {
        device == dev()
    }
}
struct TestBackend;
impl controller::ControllerBackend for TestBackend {
    fn kind(&self) -> controller::ControllerKind {
        controller::ControllerKind::IoApic
    }
    fn capabilities(&self) -> controller::Capabilities {
        controller::Capabilities::ROUTE.union(controller::Capabilities::AFFINITY)
    }
    fn plan(&self, request: &controller::RouteRequest) -> error::Result<controller::RoutePlan> {
        let source_gsi = match request.source {
            source::InterruptSource::Gsi { gsi } => gsi,
            _ => return Err(error::I2Error::Unsupported),
        };
        Ok(controller::RoutePlan::IoApic {
            gsi: source_gsi,
            lo: request.vector.raw() as u32,
            hi: request.destination.apic_id,
        })
    }
    fn apply(
        &mut self,
        _: &controller::RoutePlan,
        _: &policy::HardwareAuthorization,
    ) -> error::Result<()> {
        Ok(())
    }
    fn clear(
        &mut self,
        _: &controller::RoutePlan,
        _: &policy::HardwareAuthorization,
    ) -> error::Result<()> {
        Ok(())
    }
}
struct Permit;
impl policy::HardwareGate for Permit {
    fn permit(&self, _: policy::HwOp) -> bool {
        true
    }
}
fn test_descriptor(gsi: u32) -> descriptor::InterruptDescriptor {
    descriptor::InterruptDescriptor::new(
        source::InterruptSource::Gsi { gsi },
        trigger::LineMode::LEVEL_LOW,
        affinity::Affinity::single(0).unwrap(),
        Some(dev()),
    )
    .unwrap()
}
fn test_cpus() -> destination::CpuMap {
    let mut cpus = destination::CpuMap::new();
    cpus.insert(destination::Cpu {
        logical: 0,
        apic_id: 1,
        online: true,
    })
    .unwrap();
    cpus
}
fn test_manager<'a>(irqs: &'a IrqTable, vectors: u16) -> manager::InterruptManager<'a> {
    manager::InterruptManager::new(
        irqs,
        test_cpus(),
        manager::ManagerConfig {
            vector_count: vectors,
            io_apic_present: true,
            allow_message_signalled: false,
        },
    )
}
#[test]
fn manager_refuses_activation_until_handler_is_registered() {
    let irqs = IrqTable::new();
    let mut manager = test_manager(&irqs, 4);
    let route = manager
        .create_route(&TestDir, &TestBackend, holder(), test_descriptor(3))
        .unwrap();
    assert_eq!(
        manager.activate_route(&route, &mut TestBackend, &Permit),
        Err(error::I2Error::HandlerNotBound)
    );
}
#[test]
fn manager_rejects_duplicate_physical_source() {
    let irqs = IrqTable::new();
    let mut manager = test_manager(&irqs, 4);
    manager
        .create_route(&TestDir, &TestBackend, holder(), test_descriptor(3))
        .unwrap();
    assert_eq!(
        manager.create_route(&TestDir, &TestBackend, holder(), test_descriptor(3)),
        Err(error::I2Error::DuplicateRoute)
    );
}
#[test]
fn manager_enforces_configured_vector_quota() {
    let irqs = IrqTable::new();
    let mut manager = test_manager(&irqs, 1);
    manager
        .create_route(&TestDir, &TestBackend, holder(), test_descriptor(3))
        .unwrap();
    assert_eq!(
        manager.create_route(&TestDir, &TestBackend, holder(), test_descriptor(4)),
        Err(error::I2Error::VectorExhausted)
    );
}
#[test]
fn manager_completes_handler_route_lifecycle() {
    let irqs = IrqTable::new();
    let mut manager = test_manager(&irqs, 4);
    let route = manager
        .create_route(&TestDir, &TestBackend, holder(), test_descriptor(3))
        .unwrap();
    let token = manager.register_route_handler(&route, hit, 0).unwrap();
    manager
        .activate_route(&route, &mut TestBackend, &Permit)
        .unwrap();
    assert_eq!(
        manager.route(&route).unwrap().state(),
        route::RouteState::Active
    );
    manager.remove_handler(&token, holder()).unwrap();
    manager
        .remove_route(&route, &mut TestBackend, &Permit)
        .unwrap();
    assert_eq!(
        manager.route(&route).err(),
        Some(error::I2Error::RouteNotFound)
    );
}
#[test]
fn cpu_online_state_is_mutable_and_reflected_in_mask() {
    let mut cpus = test_cpus();
    assert_eq!(cpus.online_mask(), 1);
    cpus.set_online(0, false).unwrap();
    assert_eq!(cpus.online_mask(), 0);
    assert_eq!(
        cpus.select(affinity::Affinity::single(0).unwrap()),
        Err(error::I2Error::NoCpuAvailable)
    );
}

#[test]
fn cpu_map_from_apic_ids_starts_with_bsp_online() {
    let cpus = destination::CpuMap::from_apic_ids(&[2, 7, 11]).unwrap();
    assert_eq!(cpus.online_mask(), 1);
    assert_eq!(
        cpus.select(affinity::Affinity::single(0).unwrap())
            .unwrap()
            .apic_id,
        2
    );
}
#[test]
fn all_affinity_covers_only_present_cpus() {
    let cpus = destination::CpuMap::from_apic_ids(&[0, 3, 8]).unwrap();
    assert_eq!(affinity::Affinity::all(&cpus).mask(), 0b111);
}
#[test]
fn descriptor_rejects_pic_cascade_line() {
    assert_eq!(
        descriptor::InterruptDescriptor::new(
            source::InterruptSource::Legacy { irq: 2 },
            trigger::LineMode::EDGE_HIGH,
            affinity::Affinity::single(0).unwrap(),
            None,
        ),
        Err(error::I2Error::InvalidDescriptor)
    );
}

#[test]
fn cpu_map_rejects_duplicate_apic_ids() {
    let mut cpus = destination::CpuMap::new();
    cpus.insert(destination::Cpu {
        logical: 0,
        apic_id: 4,
        online: true,
    })
    .unwrap();
    assert_eq!(
        cpus.insert(destination::Cpu {
            logical: 1,
            apic_id: 4,
            online: false
        }),
        Err(error::I2Error::InvalidCpu)
    );
}
#[test]
fn global_gsi_is_not_falsely_routed_through_legacy_pic() {
    let irqs = IrqTable::new();
    let mut manager = manager::InterruptManager::new(
        &irqs,
        test_cpus(),
        manager::ManagerConfig {
            vector_count: 4,
            io_apic_present: false,
            allow_message_signalled: false,
        },
    );
    assert_eq!(
        manager.create_route(&TestDir, &TestBackend, holder(), test_descriptor(3)),
        Err(error::I2Error::Unsupported)
    );
}
#[test]
fn legacy_pic_source_uses_reserved_vector_range() {
    struct PicBackend;
    impl controller::ControllerBackend for PicBackend {
        fn kind(&self) -> controller::ControllerKind {
            controller::ControllerKind::Pic
        }
        fn capabilities(&self) -> controller::Capabilities {
            controller::Capabilities::ROUTE
        }
        fn plan(&self, r: &controller::RouteRequest) -> error::Result<controller::RoutePlan> {
            let source::InterruptSource::Legacy { irq } = r.source else {
                return Err(error::I2Error::Unsupported);
            };
            Ok(controller::RoutePlan::Pic {
                irq,
                vector: r.vector.raw(),
            })
        }
        fn apply(
            &mut self,
            _: &controller::RoutePlan,
            _: &policy::HardwareAuthorization,
        ) -> error::Result<()> {
            Ok(())
        }
        fn clear(
            &mut self,
            _: &controller::RoutePlan,
            _: &policy::HardwareAuthorization,
        ) -> error::Result<()> {
            Ok(())
        }
    }
    let irqs = IrqTable::new();
    let mut manager = manager::InterruptManager::new(
        &irqs,
        test_cpus(),
        manager::ManagerConfig {
            vector_count: 1,
            io_apic_present: false,
            allow_message_signalled: false,
        },
    );
    let d = descriptor::InterruptDescriptor::new(
        source::InterruptSource::Legacy { irq: 1 },
        trigger::LineMode::EDGE_HIGH,
        affinity::Affinity::single(0).unwrap(),
        None,
    )
    .unwrap();
    let route = manager
        .create_route(&TestDir, &PicBackend, holder(), d)
        .unwrap();
    assert_eq!(manager.route(&route).unwrap().vector().raw(), 0x21);
}
#[test]
fn active_route_audit_requires_live_handler_ownership() {
    let irqs = IrqTable::new();
    let mut manager = test_manager(&irqs, 4);
    let route = manager
        .create_route(&TestDir, &TestBackend, holder(), test_descriptor(3))
        .unwrap();
    let token = manager.register_route_handler(&route, hit, 0).unwrap();
    manager
        .activate_route(&route, &mut TestBackend, &Permit)
        .unwrap();
    assert!(manager.audit().is_clean());
    manager.remove_handler(&token, holder()).unwrap();
    assert!(!manager.audit().is_clean());
}

#[test]
fn planned_route_affinity_can_move_to_an_online_cpu() {
    let irqs = IrqTable::new();
    let mut cpus = test_cpus();
    cpus.insert(destination::Cpu {
        logical: 1,
        apic_id: 8,
        online: true,
    })
    .unwrap();
    let mut manager = manager::InterruptManager::new(
        &irqs,
        cpus,
        manager::ManagerConfig {
            vector_count: 4,
            io_apic_present: true,
            allow_message_signalled: false,
        },
    );
    let route = manager
        .create_route(&TestDir, &TestBackend, holder(), test_descriptor(3))
        .unwrap();
    manager
        .update_affinity(&route, &TestBackend, affinity::Affinity::single(1).unwrap())
        .unwrap();
    assert_eq!(manager.route(&route).unwrap().destination().cpu, 1);
}

#[test]
fn failed_controller_activation_is_audited_and_recoverable() {
    struct FailBackend;
    impl controller::ControllerBackend for FailBackend {
        fn kind(&self) -> controller::ControllerKind {
            controller::ControllerKind::IoApic
        }
        fn capabilities(&self) -> controller::Capabilities {
            controller::Capabilities::ROUTE.union(controller::Capabilities::AFFINITY)
        }
        fn plan(&self, r: &controller::RouteRequest) -> error::Result<controller::RoutePlan> {
            Ok(controller::RoutePlan::IoApic {
                gsi: 3,
                lo: r.vector.raw() as u32,
                hi: 1,
            })
        }
        fn apply(
            &mut self,
            _: &controller::RoutePlan,
            _: &policy::HardwareAuthorization,
        ) -> error::Result<()> {
            Err(error::I2Error::ControllerFault)
        }
        fn clear(
            &mut self,
            _: &controller::RoutePlan,
            _: &policy::HardwareAuthorization,
        ) -> error::Result<()> {
            Ok(())
        }
    }
    let irqs = IrqTable::new();
    let mut manager = test_manager(&irqs, 4);
    let route = manager
        .create_route(&TestDir, &FailBackend, holder(), test_descriptor(3))
        .unwrap();
    let token = manager.register_route_handler(&route, hit, 0).unwrap();
    assert_eq!(
        manager.activate_route(&route, &mut FailBackend, &Permit),
        Err(error::I2Error::ControllerFault)
    );
    assert_eq!(
        manager.route(&route).unwrap().state(),
        route::RouteState::Failed
    );
    assert!(!manager.audit().is_clean());
    manager.remove_handler(&token, holder()).unwrap();
    manager
        .remove_route(&route, &mut FailBackend, &Permit)
        .unwrap();
    assert!(manager.audit().is_clean());
}

#[test]
fn manager_rejects_backends_missing_required_affinity_capability() {
    struct NoAffinity;
    impl controller::ControllerBackend for NoAffinity {
        fn kind(&self) -> controller::ControllerKind {
            controller::ControllerKind::IoApic
        }
        fn capabilities(&self) -> controller::Capabilities {
            controller::Capabilities::ROUTE
        }
        fn plan(&self, _: &controller::RouteRequest) -> error::Result<controller::RoutePlan> {
            Err(error::I2Error::Unsupported)
        }
        fn apply(
            &mut self,
            _: &controller::RoutePlan,
            _: &policy::HardwareAuthorization,
        ) -> error::Result<()> {
            Ok(())
        }
        fn clear(
            &mut self,
            _: &controller::RoutePlan,
            _: &policy::HardwareAuthorization,
        ) -> error::Result<()> {
            Ok(())
        }
    }
    let irqs = IrqTable::new();
    let mut manager = test_manager(&irqs, 4);
    assert_eq!(
        manager.create_route(&TestDir, &NoAffinity, holder(), test_descriptor(3)),
        Err(error::I2Error::Unsupported)
    );
}

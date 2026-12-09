/*
 * Copyright (c) 2020, Liav A. <liavalb@hotmail.co.il>
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#include <AK/ByteReader.h>
#include <AK/Error.h>
#include <AK/HashTable.h>
#include <AK/NeverDestroyed.h>
#include <AK/Singleton.h>
#if ARCH(X86_64)
#    include <Kernel/Arch/x86_64/PCI/Controller/PIIX4HostBridge.h>
#endif
#include <Kernel/Bus/PCI/Access.h>
#include <Kernel/Bus/PCI/Controller/MemoryBackedHostBridge.h>
#include <Kernel/Bus/PCI/Initializer.h>
#include <Kernel/Debug.h>
#include <Kernel/Firmware/ACPI/Definitions.h>
#include <Kernel/Memory/MemoryManager.h>
#include <Kernel/Memory/Region.h>
#include <Kernel/Memory/TypedMapping.h>
#include <Kernel/Sections.h>

namespace Kernel::PCI {

#define PCI_MMIO_CONFIG_SPACE_SIZE 4096

static Singleton<Access> s_the;
static NeverDestroyed<Vector<NonnullOwnPtr<Driver>>> s_available_drivers;

Access& Access::the()
{
    VERIFY(!is_disabled());
    return *s_the;
}

bool Access::is_initialized()
{
    return s_the.is_initialized();
}

bool Access::is_hardware_disabled()
{
    return g_pci_access_io_probe_failed.was_set();
}

bool Access::is_disabled()
{
    return g_pci_access_is_disabled_from_commandline.was_set() || g_pci_access_io_probe_failed.was_set();
}

ErrorOr<void> Access::register_driver(NonnullOwnPtr<Driver>&& driver)
{
    TRY(s_available_drivers->try_append(move(driver)));
    return {};
}

ErrorOr<void> Access::probe_drivers()
{
    Vector<NonnullRefPtr<DeviceIdentifier>> device_identifiers;
    {
        SpinlockLocker locker(m_access_lock);
        TRY(device_identifiers.try_extend(m_device_identifiers));
    }

    for (auto& device_identifier : device_identifiers) {
        device_identifier->driver({}).with([device_identifier](Driver const*& current_driver) {
            if (current_driver != nullptr)
                return;

            for (auto const& driver : *s_available_drivers) {
                auto probe_result = driver->probe(device_identifier);
                if (probe_result.is_error()) {
                    if (probe_result.error().code() != ENOTSUP)
                        dmesgln("PCI: Failed to probe {} on {}: {}", driver->name(), device_identifier->address(), probe_result.error());
                    continue;
                }

                current_driver = driver.ptr();
                dbgln("PCI: Attached device {} to driver {}", device_identifier->address(), driver->name());
                break;
            }
        });
    }

    return {};
}

UNMAP_AFTER_INIT bool Access::find_and_register_pci_host_bridges_from_acpi_mcfg_table(PhysicalAddress mcfg_table)
{
    constexpr size_t MAX_MCFG_TABLE_LENGTH = 1u << 20;

    u32 length = 0;
    u8 revision = 0;
    {
        auto mapped_mcfg_table_or_error = Memory::map_typed<ACPI::Structures::SDTHeader>(mcfg_table);
        if (mapped_mcfg_table_or_error.is_error()) {
            dbgln("Failed to map MCFG table header");
            return false;
        }
        auto mapped_mcfg_table = mapped_mcfg_table_or_error.release_value();
        length = mapped_mcfg_table->length;
        revision = mapped_mcfg_table->revision;
    }

    if (length < sizeof(ACPI::Structures::MCFG) || length > MAX_MCFG_TABLE_LENGTH) {
        dbgln("PCI: Invalid MCFG table length {}", length);
        return false;
    }
    if (revision != 1) {
        dbgln("PCI: Unsupported MCFG revision {}", revision);
        return false;
    }

    auto descriptor_bytes = length - sizeof(ACPI::Structures::MCFG);
    if (descriptor_bytes == 0 || descriptor_bytes % sizeof(ACPI::Structures::PCI_MMIO_Descriptor) != 0) {
        dbgln("PCI: Invalid MCFG allocation structure length");
        return false;
    }

    auto mapping_length = static_cast<size_t>(length);
    if (Checked<size_t>::addition_would_overflow(mapping_length, mcfg_table.offset_in_page())) {
        dbgln("PCI: MCFG mapping length overflow");
        return false;
    }
    mapping_length += mcfg_table.offset_in_page();
    auto region_size_or_error = Memory::page_round_up(mapping_length);
    if (region_size_or_error.is_error()) {
        dbgln("Failed to round up MCFG mapping length {}", mapping_length);
        return false;
    }

    auto mcfg_region_or_error = MM.allocate_mmio_kernel_region(mcfg_table.page_base(), region_size_or_error.value(), "PCI Parsing MCFG"sv, Memory::Region::Access::ReadWrite);
    if (mcfg_region_or_error.is_error())
        return false;
    auto mcfg_region = mcfg_region_or_error.release_value();
    auto& mcfg = *(ACPI::Structures::MCFG*)mcfg_region->vaddr().offset(mcfg_table.offset_in_page()).as_ptr();

    if (mcfg.header.length != length || mcfg.reserved != 0) {
        dbgln("PCI: MCFG header changed or reserved field is nonzero");
        return false;
    }

    auto descriptor_count = descriptor_bytes / sizeof(ACPI::Structures::PCI_MMIO_Descriptor);
    dbgln_if(PCI_DEBUG, "PCI: MCFG, length: {}, revision: {}, allocation structures: {}", length, revision, descriptor_count);

    // Validate every allocation structure before registering any host bridge. A malformed
    // later entry must not leave a partially initialized PCI topology behind.
    for (size_t index = 0; index < descriptor_count; ++index) {
        auto const& descriptor = mcfg.descriptors[index];
        u8 start_bus = descriptor.start_pci_bus;
        u8 end_bus = descriptor.end_pci_bus;
        u64 start_addr = descriptor.base_addr;
        u16 segment_group = descriptor.seg_group_number;

        constexpr u64 ecam_bytes_per_bus = 1ull << 20;
        auto bus_count = static_cast<u64>(end_bus) - start_bus + 1;
        auto ecam_end_offset = bus_count * ecam_bytes_per_bus - 1;
        if (descriptor.reserved != 0 || start_bus > end_bus || start_addr == 0 || (start_addr & (ecam_bytes_per_bus - 1)) != 0 || start_addr > (~0ull - ecam_end_offset)) {
            dbgln("PCI: Invalid or overflowing MCFG allocation structure {}", index);
            return false;
        }

        for (size_t previous = 0; previous < index; ++previous) {
            if (mcfg.descriptors[previous].seg_group_number == segment_group) {
                dbgln("PCI: Duplicate MCFG segment group {}", segment_group);
                return false;
            }
        }
    }

    for (size_t index = 0; index < descriptor_count; ++index) {
        auto const& descriptor = mcfg.descriptors[index];
        Domain pci_domain { descriptor.seg_group_number, descriptor.start_pci_bus, descriptor.end_pci_bus };
        dmesgln("PCI: New PCI domain {} @ {}, PCI buses ({}-{})", descriptor.seg_group_number, PhysicalAddress { descriptor.base_addr }, descriptor.start_pci_bus, descriptor.end_pci_bus);
        auto host_bridge = MemoryBackedHostBridge::must_create(pci_domain, PhysicalAddress { descriptor.base_addr });
        add_host_controller(move(host_bridge));
    }

    return true;
}

UNMAP_AFTER_INIT bool Access::initialize_for_multiple_pci_domains(PhysicalAddress mcfg_table)
{
    VERIFY(!Access::is_initialized());
    auto& access = Access::the();
    if (!access.find_and_register_pci_host_bridges_from_acpi_mcfg_table(mcfg_table))
        return false;
    access.rescan_hardware();
    dbgln_if(PCI_DEBUG, "PCI: access for multiple PCI domain initialised.");
    return true;
}

#if ARCH(X86_64)
UNMAP_AFTER_INIT bool Access::initialize_for_one_pci_domain()
{
    auto& access = Access::the();
    // This can be used as a fallback after MCFG validation failed. In that case
    // the singleton exists, but no host controllers or devices have been added.
    VERIFY(access.m_host_controllers.is_empty());
    VERIFY(access.m_device_identifiers.is_empty());

    auto host_bridge = PIIX4HostBridge::must_create_with_io_access();
    access.add_host_controller(move(host_bridge));
    access.rescan_hardware();
    dbgln_if(PCI_DEBUG, "PCI: access for one PCI domain initialised.");
    return true;
}
#endif

ErrorOr<void> Access::add_host_controller_and_scan_for_devices(NonnullOwnPtr<HostController> controller)
{
    SpinlockLocker locker(m_access_lock);
    SpinlockLocker scan_locker(m_scan_lock);
    auto domain_number = controller->domain_number();

    VERIFY(!m_host_controllers.contains(domain_number));
    // Note: We need to register the new controller as soon as possible, and
    // definitely before enumerating devices behind that.
    m_host_controllers.set(domain_number, move(controller));
    m_host_controllers.get(domain_number).value()->enumerate_attached_devices([&](EnumerableDeviceIdentifier const& device_identifier) {
        auto device_identifier_or_error = DeviceIdentifier::from_enumerable_identifier(device_identifier);
        if (device_identifier_or_error.is_error()) {
            dmesgln("PCI: Skipping malformed device {}: {}", device_identifier.address(), device_identifier_or_error.error());
            return;
        }
        if (m_device_identifiers.try_append(device_identifier_or_error.release_value()).is_error())
            dmesgln("PCI: Out of memory while recording device {}", device_identifier.address());
    });
    return {};
}

UNMAP_AFTER_INIT void Access::add_host_controller(NonnullOwnPtr<HostController> controller)
{
    auto domain_number = controller->domain_number();
    m_host_controllers.set(domain_number, move(controller));
}

UNMAP_AFTER_INIT Access::Access() = default;

UNMAP_AFTER_INIT void Access::configure_pci_space(HostController& host_controller, PCIConfiguration& config)
{
    SpinlockLocker locker(m_access_lock);
    SpinlockLocker scan_locker(m_scan_lock);
    host_controller.configure_attached_devices(config);
}

UNMAP_AFTER_INIT void Access::rescan_hardware()
{
    SpinlockLocker locker(m_access_lock);
    SpinlockLocker scan_locker(m_scan_lock);
    VERIFY(m_device_identifiers.is_empty());
    for (auto& [_, host_controller] : m_host_controllers) {
        host_controller->enumerate_attached_devices([this, &host_controller](EnumerableDeviceIdentifier const& device_identifier) {
            auto device_identifier_or_error = DeviceIdentifier::from_enumerable_identifier(device_identifier);
            if (device_identifier_or_error.is_error()) {
                dmesgln("PCI: Skipping malformed device {}: {}", device_identifier.address(), device_identifier_or_error.error());
                return;
            }
            auto identifier = device_identifier_or_error.release_value();
            if (!(identifier->class_code().value() == to_underlying(ClassID::Bridge) && identifier->subclass_code().value() == 0)) {
                auto command = host_controller->read16_field(identifier->address().bus(), identifier->address().device(), identifier->address().function(), RegisterOffset::COMMAND);
                host_controller->write16_field(identifier->address().bus(), identifier->address().device(), identifier->address().function(), RegisterOffset::COMMAND, command & ~0x4u);
            }
            if (m_device_identifiers.try_append(move(identifier)).is_error())
                dmesgln("PCI: Out of memory while recording device {}", device_identifier.address());
        });
    }
}

ErrorOr<void> Access::fast_enumerate(Function<void(DeviceIdentifier const&)>& callback) const
{
    // Note: We hold the m_access_lock for a brief moment just to ensure we get
    // a complete Vector in case someone wants to mutate it.
    Vector<NonnullRefPtr<DeviceIdentifier>> device_identifiers;
    {
        SpinlockLocker locker(m_access_lock);
        TRY(device_identifiers.try_extend(m_device_identifiers));
    }
    for (auto const& device_identifier : device_identifiers) {
        callback(device_identifier);
    }
    return {};
}

DeviceIdentifier const& Access::get_device_identifier(Address address) const
{
    for (auto& device_identifier : m_device_identifiers) {
        auto device_address = device_identifier->address();
        if (device_address.domain() == address.domain()
            && device_address.bus() == address.bus()
            && device_address.device() == address.device()
            && device_address.function() == address.function()) {
            return device_identifier;
        }
    }
    VERIFY_NOT_REACHED();
}

void Access::write8_field(DeviceIdentifier const& identifier, u32 field, u8 value)
{
    VERIFY(identifier.operation_lock().is_locked());
    SpinlockLocker locker(m_access_lock);
    VERIFY(m_host_controllers.contains(identifier.address().domain()));
    auto& controller = *m_host_controllers.get(identifier.address().domain()).value();
    controller.write8_field(identifier.address().bus(), identifier.address().device(), identifier.address().function(), field, value);
}
void Access::write16_field(DeviceIdentifier const& identifier, u32 field, u16 value)
{
    VERIFY(identifier.operation_lock().is_locked());
    SpinlockLocker locker(m_access_lock);
    VERIFY(m_host_controllers.contains(identifier.address().domain()));
    auto& controller = *m_host_controllers.get(identifier.address().domain()).value();
    controller.write16_field(identifier.address().bus(), identifier.address().device(), identifier.address().function(), field, value);
}
void Access::write32_field(DeviceIdentifier const& identifier, u32 field, u32 value)
{
    VERIFY(identifier.operation_lock().is_locked());
    SpinlockLocker locker(m_access_lock);
    VERIFY(m_host_controllers.contains(identifier.address().domain()));
    auto& controller = *m_host_controllers.get(identifier.address().domain()).value();
    controller.write32_field(identifier.address().bus(), identifier.address().device(), identifier.address().function(), field, value);
}

u8 Access::read8_field(DeviceIdentifier const& identifier, RegisterOffset field)
{
    VERIFY(identifier.operation_lock().is_locked());
    return read8_field(identifier, to_underlying(field));
}
u16 Access::read16_field(DeviceIdentifier const& identifier, RegisterOffset field)
{
    VERIFY(identifier.operation_lock().is_locked());
    return read16_field(identifier, to_underlying(field));
}

u8 Access::read8_field(DeviceIdentifier const& identifier, u32 field)
{
    VERIFY(identifier.operation_lock().is_locked());
    SpinlockLocker locker(m_access_lock);
    VERIFY(m_host_controllers.contains(identifier.address().domain()));
    auto& controller = *m_host_controllers.get(identifier.address().domain()).value();
    return controller.read8_field(identifier.address().bus(), identifier.address().device(), identifier.address().function(), field);
}
u16 Access::read16_field(DeviceIdentifier const& identifier, u32 field)
{
    VERIFY(identifier.operation_lock().is_locked());
    SpinlockLocker locker(m_access_lock);
    VERIFY(m_host_controllers.contains(identifier.address().domain()));
    auto& controller = *m_host_controllers.get(identifier.address().domain()).value();
    return controller.read16_field(identifier.address().bus(), identifier.address().device(), identifier.address().function(), field);
}
u32 Access::read32_field(DeviceIdentifier const& identifier, u32 field)
{
    VERIFY(identifier.operation_lock().is_locked());
    SpinlockLocker locker(m_access_lock);
    VERIFY(m_host_controllers.contains(identifier.address().domain()));
    auto& controller = *m_host_controllers.get(identifier.address().domain()).value();
    return controller.read32_field(identifier.address().bus(), identifier.address().device(), identifier.address().function(), field);
}

ErrorOr<PhysicalAddress> Access::translate_bus_address_to_host_address(DeviceIdentifier const& identifier, BARSpaceType address_space_type, u64 bus_address)
{
    VERIFY(m_host_controllers.contains(identifier.address().domain()));
    auto& controller = *m_host_controllers.get(identifier.address().domain()).value();
    return controller.translate_bus_address_to_host_address(address_space_type, bus_address);
}

}

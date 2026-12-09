/*
 * Copyright (c) 2024, Idan Horowitz <idan.horowitz@serenityos.org>
 * Copyright (c) 2025, Sönke Holz <soenke.holz@serenityos.org>
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#include <Kernel/Boot/CommandLine.h>
#include <Kernel/Bus/PCI/API.h>
#include <Kernel/Bus/PCI/BarMapping.h>
#include <Kernel/Bus/PCI/Driver.h>
#include <Kernel/Bus/PCI/IDs.h>
#include <Kernel/Bus/USB/USBManagement.h>
#include <Kernel/Bus/USB/xHCI/PCIxHCIController.h>
#include <Kernel/Bus/USB/xHCI/Registers.h>

namespace Kernel::USB::xHCI {

static ErrorOr<void> validate_xhci_register_layout(Memory::TypedMapping<u8> const& mapping)
{
    if (mapping.length < sizeof(CapabilityRegisters))
        return EINVAL;

    auto const* capabilities = reinterpret_cast<CapabilityRegisters const volatile*>(mapping.ptr());
    auto capability_length = static_cast<size_t>(capabilities->capability_register_length);
    auto port_count = static_cast<size_t>(capabilities->structural_parameters.number_of_ports);
    auto slot_count = static_cast<size_t>(capabilities->structural_parameters.number_of_device_slots);
    auto interrupter_count = static_cast<size_t>(capabilities->structural_parameters.number_of_interrupters);

    if (capability_length < sizeof(CapabilityRegisters) || (capability_length & 0x3) != 0
        || capability_length > mapping.length || port_count == 0 || slot_count == 0 || interrupter_count == 0)
        return EINVAL;

    // This implementation programs 64-bit DMA addresses. Do not run a controller
    // that cannot address the physical pages returned by the current DMA allocator.
    if (!capabilities->capability_parameters_1._64bit_addressing_capability)
        return ENOTSUP;

    auto operational_offset = capability_length;
    auto operational_length = __builtin_offsetof(OperationalRegisters, port_registers) + port_count * sizeof(PortRegisters);
    if (operational_offset > mapping.length || operational_length > mapping.length - operational_offset)
        return EINVAL;

    auto runtime_offset = static_cast<size_t>(capabilities->runtime_register_space_offset);
    auto runtime_length = __builtin_offsetof(RuntimeRegisters, interrupter_registers) + sizeof(InterrupterRegisters);
    if ((runtime_offset & 0x1f) != 0 || runtime_offset > mapping.length || runtime_length > mapping.length - runtime_offset)
        return EINVAL;

    auto doorbell_offset = static_cast<size_t>(capabilities->doorbell_offset);
    auto doorbell_count = slot_count + 1;
    auto doorbell_length = doorbell_count * sizeof(DoorbellRegister);
    if ((doorbell_offset & 0x3) != 0 || doorbell_offset > mapping.length || doorbell_length > mapping.length - doorbell_offset)
        return EINVAL;

    return {};
}

ErrorOr<NonnullLockRefPtr<PCIxHCIController>> PCIxHCIController::try_to_initialize(PCI::DeviceIdentifier const& pci_device_identifier)
{
    // Map and validate the controller register layout before enabling PCI
    // decoding or bus mastering. A malformed BAR/offset must not become an MMIO fault.
    auto bar0_value = PCI::get_BAR(pci_device_identifier, PCI::HeaderType0BaseRegister::BAR0);
    auto bar0_memory_type = (bar0_value >> 1) & 0b11u;
    if (bar0_value == 0 || (bar0_value & 1u) != 0 || bar0_memory_type == 1 || bar0_memory_type == 3)
        return EINVAL;

    auto registers_mapping = TRY(PCI::map_bar<u8>(pci_device_identifier, PCI::HeaderType0BaseRegister::BAR0));

    u16 original_command;
    {
        SpinlockLocker locker(pci_device_identifier.operation_lock());
        original_command = PCI::read16_locked(pci_device_identifier, PCI::RegisterOffset::COMMAND);
    }
    PCI::enable_memory_space(pci_device_identifier);
    if (auto validation = validate_xhci_register_layout(registers_mapping); validation.is_error()) {
        SpinlockLocker locker(pci_device_identifier.operation_lock());
        PCI::write16_locked(pci_device_identifier, PCI::RegisterOffset::COMMAND, original_command & ~(1u << 2));
        return validation.release_error();
    }
    // Stop firmware-owned DMA while the OS takes ownership and rebuilds the rings.
    PCI::disable_bus_mastering(pci_device_identifier);
    auto controller = TRY(adopt_nonnull_lock_ref_or_enomem(new (nothrow) PCIxHCIController(pci_device_identifier, move(registers_mapping))));

    auto interrupt_type = TRY(controller->reserve_irqs(1, PCI::AllowedInterruptTypes::PinAndMSIAndMSIX)); // TODO: Support more than one interrupter using MSI/MSI-X
    controller->m_using_message_signalled_interrupts = interrupt_type != PCI::InterruptType::PIN;

    auto initialization_result = controller->initialize();
    if (initialization_result.is_error()) {
        // Initialization may fail after the controller has been started. Stop
        // it and revoke bus mastering before the controller object releases DMA rings.
        (void)controller->stop();
        PCI::disable_bus_mastering(pci_device_identifier);
        return initialization_result.release_error();
    }
    return controller;
}

UNMAP_AFTER_INIT PCIxHCIController::PCIxHCIController(PCI::DeviceIdentifier const& pci_device_identifier, Memory::TypedMapping<u8> registers_mapping)
    : xHCIController(move(registers_mapping))
    , PCI::Device(pci_device_identifier)
{
    if (device_identifier().hardware_id().vendor_id == PCI::VendorID::Intel)
        intel_quirk_enable_xhci_ports();
}

void PCIxHCIController::enable_dma()
{
    PCI::enable_bus_mastering(device_identifier());
}

void PCIxHCIController::disable_dma()
{
    PCI::disable_bus_mastering(device_identifier());
}

void PCIxHCIController::intel_quirk_enable_xhci_ports()
{
    // Intel chipsets that include both xHCI and EHCI USB controllers default to configuring their USB ports to be attached to the EHCI controller,
    // Attach them to the xHCI controller instead.
    bool ehci_controller_found = false;
    MUST(PCI::enumerate([&ehci_controller_found](PCI::DeviceIdentifier const& device_identifier) {
        if (device_identifier.hardware_id().vendor_id != PCI::VendorID::Intel
            || device_identifier.class_code() != PCI::ClassID::SerialBus
            || device_identifier.subclass_code() != PCI::SerialBus::SubclassID::USB
            || device_identifier.prog_if() != PCI::SerialBus::USBProgIf::EHCI)
            return;
        ehci_controller_found = true;
    }));
    if (!ehci_controller_found)
        return;
    dmesgln_xhci("Switching Intel chipset USB ports to xHCI instead of EHCI");
    SpinlockLocker const locker(device_identifier().operation_lock());
    // Enable USB3 Ports
    PCI::write32_locked(device_identifier(), intel_xhci_usb3_port_super_speed_enable_offset, PCI::read32_locked(device_identifier(), intel_xhci_usb3_port_routing_mask_offset));
    // Enable USB2 Ports
    PCI::write32_locked(device_identifier(), intel_xhci_usb2_port_routing_offset, PCI::read32_locked(device_identifier(), intel_xhci_usb2_port_routing_mask_offset));
}

ErrorOr<NonnullOwnPtr<xHCIInterrupter>> PCIxHCIController::create_interrupter(u16 interrupter_id)
{
    return TRY(xHCIPCIInterrupter::create(*this, interrupter_id));
}

ErrorOr<NonnullOwnPtr<xHCIPCIInterrupter>> xHCIPCIInterrupter::create(PCIxHCIController& controller, u16 interrupter_id)
{
    auto irq = TRY(controller.allocate_irq(0));
    return TRY(adopt_nonnull_own_or_enomem(new (nothrow) xHCIPCIInterrupter(controller, interrupter_id, irq)));
}

xHCIPCIInterrupter::xHCIPCIInterrupter(PCIxHCIController& controller, u16 interrupter_id, InterruptNumber irq)
    : xHCIInterrupter(controller, interrupter_id)
    , PCI::IRQHandler(controller, irq)
{
    enable_irq();
}

bool xHCIPCIInterrupter::handle_irq()
{
    xHCIInterrupter::handle_interrupt();
    return true;
}

PCI_DRIVER(xHCIDriver);

ErrorOr<void> xHCIDriver::probe(PCI::DeviceIdentifier const& pci_device_identifier) const
{
    if (kernel_command_line().disable_usb())
        return EPERM;

    if (pci_device_identifier.class_code() != PCI::ClassID::SerialBus
        || pci_device_identifier.subclass_code() != PCI::SerialBus::SubclassID::USB
        || pci_device_identifier.prog_if() != PCI::SerialBus::USBProgIf::xHCI)
        return ENOTSUP;

    auto controller = TRY(PCIxHCIController::try_to_initialize(pci_device_identifier));
    USB::USBManagement::the().add_controller(controller);
    return {};
}

}

/*
 * Copyright (c) 2020, Liav A. <liavalb@hotmail.co.il>
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#include <AK/SetOnce.h>
#include <Kernel/Arch/Interrupts.h>
#include <Kernel/Arch/x86_64/IO.h>
#include <Kernel/Boot/CommandLine.h>
#include <Kernel/Bus/PCI/API.h>
#include <Kernel/Bus/PCI/Access.h>
#include <Kernel/Bus/PCI/Initializer.h>
#include <Kernel/FileSystem/SysFS/Subsystems/Bus/PCI/BusDirectory.h>
#include <Kernel/Firmware/ACPI/Parser.h>
#include <Kernel/Library/Panic.h>
#include <Kernel/Sections.h>

namespace Kernel::PCI {

READONLY_AFTER_INIT SetOnce g_pci_access_io_probe_failed;
READONLY_AFTER_INIT SetOnce g_pci_access_is_disabled_from_commandline;

static bool test_pci_io();

UNMAP_AFTER_INIT static PCIAccessLevel detect_optimal_access_type()
{
    auto boot_determined = kernel_command_line().pci_access_level();
    if (!ACPI::is_enabled() || !ACPI::Parser::the()->find_table("MCFG"sv).has_value())
        return PCIAccessLevel::IOAddressing;

    if (boot_determined != PCIAccessLevel::IOAddressing)
        return boot_determined;

    if (!g_pci_access_io_probe_failed.was_set())
        return PCIAccessLevel::IOAddressing;

    PANIC("No PCI bus access method detected!");
}

UNMAP_AFTER_INIT void initialize()
{
    if (kernel_command_line().is_pci_disabled())
        g_pci_access_is_disabled_from_commandline.set();

    Optional<PhysicalAddress> possible_mcfg;
    bool pci_io_available = false;

    // FIXME: Support accessing the PCI configuration space via the
    //        _CBA ACPI method. To do so, we likely also need to assign
    //        resources specified by the _CRS method, similar to the devicetree code.

    if (ACPI::is_enabled())
        possible_mcfg = ACPI::Parser::the()->find_table("MCFG"sv);
    pci_io_available = test_pci_io();
    if (!pci_io_available && !possible_mcfg.has_value())
        g_pci_access_io_probe_failed.set();
    if (g_pci_access_is_disabled_from_commandline.was_set() || g_pci_access_io_probe_failed.was_set())
        return;
    switch (detect_optimal_access_type()) {
    case PCIAccessLevel::MemoryAddressing: {
        if (!possible_mcfg.has_value() || !Access::initialize_for_multiple_pci_domains(possible_mcfg.value())) {
            dmesgln("PCI: MCFG unavailable or invalid; attempting legacy configuration access");
            if (!pci_io_available) {
                g_pci_access_io_probe_failed.set();
                dmesgln("PCI: No usable configuration access method; disabling PCI enumeration");
                return;
            }
            if (!Access::initialize_for_one_pci_domain()) {
                g_pci_access_io_probe_failed.set();
                dmesgln("PCI: Legacy fallback initialization failed; disabling PCI enumeration");
                return;
            }
        }
        break;
    }
    case PCIAccessLevel::IOAddressing: {
        if (!pci_io_available) {
            g_pci_access_io_probe_failed.set();
            dmesgln("PCI: Legacy configuration access unavailable; disabling PCI enumeration");
            return;
        }
        if (!Access::initialize_for_one_pci_domain()) {
            g_pci_access_io_probe_failed.set();
            dmesgln("PCI: Legacy configuration access failed; disabling PCI enumeration");
            return;
        }
        break;
    }
    default:
        VERIFY_NOT_REACHED();
    }

    PCIBusSysFSDirectory::initialize();

    // IRQ from pin-based interrupt should be set as reserved as soon as possible so that the PCI device
    // that chooses to use MSI(x) based interrupt can avoid sharing the IRQ with other devices.
    MUST(PCI::enumerate([&](DeviceIdentifier const& device_identifier) {
        // A simple sanity check to avoid getting a panic in get_interrupt_handler() before setting the IRQ as reserved.
        if (auto irq = device_identifier.interrupt_line().value(); irq < GENERIC_INTERRUPT_HANDLERS_COUNT) {
            auto& handler = get_interrupt_handler(irq);
            handler.set_reserved();
        }
    }));

    MUST(PCI::enumerate([&](DeviceIdentifier const& device_identifier) {
        dmesgln("{} {}", device_identifier.address(), device_identifier.hardware_id());
    }));
}

UNMAP_AFTER_INIT bool test_pci_io()
{
    dmesgln("Testing PCI via manual probing...");
    u32 tmp = 0x80000000;
    IO::out32(PCI::ADDRESS_PORT, tmp);
    tmp = IO::in32(PCI::ADDRESS_PORT);
    if (tmp == 0x80000000) {
        dmesgln("PCI IO supported");
        return true;
    }

    dmesgln("PCI IO not supported");
    return false;
}

}

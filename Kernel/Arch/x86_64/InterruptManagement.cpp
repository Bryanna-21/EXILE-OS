/*
 * Copyright (c) 2020, Liav A. <liavalb@hotmail.co.il>
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#include <AK/ByteReader.h>
#include <Kernel/API/Syscall.h>
#include <Kernel/Arch/Interrupts.h>
#include <Kernel/Arch/x86_64/InterruptManagement.h>
#include <Kernel/Arch/x86_64/Interrupts/APIC.h>
#include <Kernel/Arch/x86_64/Interrupts/IOAPIC.h>
#include <Kernel/Arch/x86_64/Interrupts/PIC.h>
#include <Kernel/Arch/x86_64/Interrupts/PICSpuriousInterruptHandler.h>
#include <Kernel/Boot/CommandLine.h>
#include <Kernel/Firmware/ACPI/StaticParsing.h>
#include <Kernel/Interrupts/InterruptDisabler.h>
#include <Kernel/Interrupts/SharedIRQHandler.h>
#include <Kernel/Memory/TypedMapping.h>
#include <Kernel/Sections.h>

#define PCAT_COMPAT_FLAG 0x1

namespace Kernel {

static InterruptManagement* s_interrupt_management;

bool InterruptManagement::initialized()
{
    return (s_interrupt_management != nullptr);
}

InterruptManagement& InterruptManagement::the()
{
    VERIFY(InterruptManagement::initialized());
    return *s_interrupt_management;
}

UNMAP_AFTER_INIT void InterruptManagement::initialize()
{
    VERIFY(!InterruptManagement::initialized());
    s_interrupt_management = new InterruptManagement();
    if (kernel_command_line().is_smp_enabled_without_ioapic_enabled()) {
        dbgln("Can't enable SMP mode without IOAPIC mode being enabled");
    }
    if (!kernel_command_line().is_ioapic_enabled() && !kernel_command_line().is_smp_enabled())
        InterruptManagement::the().switch_to_pic_mode();
    else
        InterruptManagement::the().switch_to_ioapic_mode();
}

void InterruptManagement::enumerate_interrupt_handlers(Function<void(GenericInterruptHandler&)> callback)
{
    for (size_t i = 0; i < GENERIC_INTERRUPT_HANDLERS_COUNT; i++) {
        auto& handler = get_interrupt_handler(i);
        if (handler.type() == HandlerType::SharedIRQHandler) {
            static_cast<SharedIRQHandler&>(handler).enumerate_handlers(callback);
            continue;
        }
        if (handler.type() != HandlerType::UnhandledInterruptHandler)
            callback(handler);
    }
}

IRQController& InterruptManagement::get_interrupt_controller(size_t index)
{
    return *m_interrupt_controllers[index];
}

InterruptNumber InterruptManagement::acquire_mapped_interrupt_number(InterruptNumber original_irq)
{
    if (!InterruptManagement::initialized()) {
        // This is necessary, because we install UnhandledInterruptHandlers before we actually initialize the Interrupt Management object...
        return original_irq;
    }
    return InterruptManagement::the().get_mapped_interrupt_vector(original_irq);
}

InterruptNumber InterruptManagement::acquire_irq_number(InterruptNumber mapped_interrupt_vector)
{
    VERIFY(InterruptManagement::initialized());
    return InterruptManagement::the().get_irq_vector(mapped_interrupt_vector);
}

InterruptNumber InterruptManagement::get_mapped_interrupt_vector(InterruptNumber original_irq)
{
    // FIXME: For SMP configuration (with IOAPICs) use a better routing scheme to make redirections more efficient.
    return original_irq;
}

InterruptNumber InterruptManagement::get_irq_vector(InterruptNumber mapped_interrupt_vector)
{
    // FIXME: For SMP configuration (with IOAPICs) use a better routing scheme to make redirections more efficient.
    return mapped_interrupt_vector;
}

bool InterruptManagement::is_irq_supported(InterruptNumber original_irq) const
{
    if (m_interrupt_controllers.size() == 1 && m_interrupt_controllers[0]->type() == IRQControllerType::i8259)
        return original_irq.value() < 16;

    u64 gsi = original_irq.value();
    for (auto const& override : m_isa_interrupt_overrides) {
        if (override.source() == original_irq) {
            gsi = override.gsi();
            break;
        }
    }

    for (auto const& controller : m_interrupt_controllers) {
        if (controller->is_hard_disabled() || controller->type() != IRQControllerType::i82093AA)
            continue;
        auto range_start = static_cast<u64>(controller->gsi_base());
        auto range_end = range_start + controller->interrupt_vectors_count();
        if (gsi >= range_start && gsi < range_end)
            return true;
    }
    return false;
}

NonnullLockRefPtr<IRQController> InterruptManagement::get_responsible_irq_controller(InterruptNumber interrupt_vector)
{
    if (m_interrupt_controllers.size() == 1 && m_interrupt_controllers[0]->type() == IRQControllerType::i8259) {
        return m_interrupt_controllers[0];
    }

    for (auto& irq_controller : m_interrupt_controllers) {
        if (irq_controller->is_hard_disabled())
            continue;

        u64 gsi = interrupt_vector.value();
        for (auto const& override : m_isa_interrupt_overrides) {
            if (override.source() == interrupt_vector) {
                gsi = override.gsi();
                break;
            }
        }
        auto gsi_base = static_cast<u64>(irq_controller->gsi_base());
        auto gsi_end = gsi_base + irq_controller->interrupt_vectors_count();

        if (gsi >= gsi_base && gsi < gsi_end)
            return irq_controller;
    }

    VERIFY_NOT_REACHED();
}

UNMAP_AFTER_INIT ErrorOr<Optional<PhysicalAddress>> InterruptManagement::find_madt_physical_address()
{
    dbgln("Early access to ACPI tables for interrupt setup");
    auto possible_rsdp_physical_address = ACPI::StaticParsing::find_rsdp();
    if (!possible_rsdp_physical_address.has_value())
        return Optional<PhysicalAddress> {};
    auto possible_apic_physical_address = ACPI::StaticParsing::find_table(possible_rsdp_physical_address.value(), "APIC"sv);
    if (possible_apic_physical_address.is_error()) {
        dmesgln("Interrupts: Failed to validate ACPI MADT, falling back to PIC");
        return Optional<PhysicalAddress> {};
    }
    if (!possible_apic_physical_address.value().has_value())
        return Optional<PhysicalAddress> {};
    return Optional<PhysicalAddress> { possible_apic_physical_address.release_value().value() };
}

UNMAP_AFTER_INIT InterruptManagement::InterruptManagement()
{
}

UNMAP_AFTER_INIT void InterruptManagement::switch_to_pic_mode()
{
    VERIFY(m_interrupt_controllers.is_empty());
    dmesgln("Interrupts: Switch to Legacy PIC mode");
    InterruptDisabler disabler;

    m_interrupt_controllers.try_append(adopt_lock_ref(*new PIC())).release_value_but_fixme_should_propagate_errors();
    auto pic = static_ptr_cast<PIC>(m_interrupt_controllers[0]);

    PICSpuriousInterruptHandler::initialize(pic, 7);
    PICSpuriousInterruptHandler::initialize(pic, 15);
    dbgln("Interrupts: Detected {}", pic->model());
}

UNMAP_AFTER_INIT void InterruptManagement::switch_to_ioapic_mode()
{
    dmesgln("Interrupts: Switch to IOAPIC mode");
    InterruptDisabler disabler;

    auto madt_or_error = find_madt_physical_address();
    if (madt_or_error.is_error()) {
        dmesgln("Interrupts: ACPI root-table validation failed, reverting to PIC mode");
        switch_to_pic_mode();
        return;
    }
    m_madt_physical_address = madt_or_error.release_value();

    if (!m_madt_physical_address.has_value()) {
        dbgln("Interrupts: ACPI MADT is not available, reverting to PIC mode");
        switch_to_pic_mode();
        return;
    }

    dbgln("Interrupts: MADT @ P {}", m_madt_physical_address.value().as_ptr());
    if (auto result = locate_apic_data(); result.is_error()) {
        dmesgln("Interrupts: Invalid MADT while discovering controllers, reverting to PIC mode");
        m_interrupt_controllers.clear();
        m_isa_interrupt_overrides.clear();
        m_madt_physical_address = {};
        switch_to_pic_mode();
        return;
    }

    bool has_ioapic = false;
    for (auto const& controller : m_interrupt_controllers) {
        if (controller->type() == IRQControllerType::i82093AA) {
            has_ioapic = true;
            break;
        }
    }
    if (!has_ioapic) {
        dmesgln("Interrupts: No usable IOAPIC detected, reverting to PIC mode");
        m_interrupt_controllers.clear();
        m_isa_interrupt_overrides.clear();
        m_madt_physical_address = {};
        switch_to_pic_mode();
        return;
    }
    for (auto& irq_controller : m_interrupt_controllers) {
        VERIFY(irq_controller);
        if (irq_controller->type() == IRQControllerType::i8259) {
            auto pic = static_ptr_cast<PIC>(irq_controller);

            pic->hard_disable();
            dbgln("Interrupts: Detected {} - Disabled", pic->model());

            PICSpuriousInterruptHandler::initialize_for_disabled_master_pic(pic);
            PICSpuriousInterruptHandler::initialize_for_disabled_slave_pic(pic);
        } else {
            dbgln("Interrupts: Detected {}", irq_controller->model());
        }
    }

    APIC::initialize();
    if (!APIC::the().init_bsp()) {
        dmesgln("Interrupts: Local APIC initialization failed, reverting to PIC mode");
        m_interrupt_controllers.clear();
        m_isa_interrupt_overrides.clear();
        m_madt_physical_address = {};
        switch_to_pic_mode();
        return;
    }
}

UNMAP_AFTER_INIT ErrorOr<void> InterruptManagement::locate_apic_data()
{
    VERIFY(m_madt_physical_address.has_value());

    auto madt_header = TRY(Memory::map_typed<ACPI::Structures::SDTHeader>(m_madt_physical_address.value()));
    if (madt_header->length < sizeof(ACPI::Structures::MADT))
        return EINVAL;

    auto madt = TRY(Memory::map_typed<ACPI::Structures::MADT>(m_madt_physical_address.value(), madt_header->length));
    if (madt->flags & PCAT_COMPAT_FLAG)
        TRY(m_interrupt_controllers.try_append(adopt_lock_ref(*new PIC())));

    size_t entry_index = 0;
    size_t entries_length = madt->h.length - sizeof(ACPI::Structures::MADT);
    auto* madt_entry = madt->entries;
    while (entries_length > 0) {
        if (entries_length < sizeof(ACPI::Structures::MADTEntryHeader))
            return EINVAL;

        size_t entry_length = madt_entry->length;
        if (entry_length < sizeof(ACPI::Structures::MADTEntryHeader) || entry_length > entries_length)
            return EINVAL;

        if (madt_entry->type == (u8)ACPI::Structures::MADTEntryType::IOAPIC) {
            if (entry_length < sizeof(ACPI::Structures::MADTEntries::IOAPIC))
                return EINVAL;
            auto* ioapic_entry = reinterpret_cast<ACPI::Structures::MADTEntries::IOAPIC const*>(madt_entry);
            dbgln("IOAPIC found @ MADT entry {}, MMIO Registers @ {}", entry_index, PhysicalAddress(ioapic_entry->ioapic_address));
            auto ioapic_or_error = IOAPIC::create(PhysicalAddress(ioapic_entry->ioapic_address), ioapic_entry->gsi_base);
            if (ioapic_or_error.is_error())
                return ioapic_or_error.release_error();
            auto ioapic = ioapic_or_error.release_value();
            auto new_range_start = static_cast<u64>(ioapic->gsi_base());
            auto new_range_end = new_range_start + ioapic->interrupt_vectors_count();
            for (auto const& existing : m_interrupt_controllers) {
                if (existing->type() != IRQControllerType::i82093AA)
                    continue;
                auto existing_start = static_cast<u64>(existing->gsi_base());
                auto existing_end = existing_start + existing->interrupt_vectors_count();
                if (new_range_start < existing_end && existing_start < new_range_end)
                    return EINVAL;
            }
            TRY(m_interrupt_controllers.try_append(static_ptr_cast<IRQController>(move(ioapic))));
        }
        if (madt_entry->type == (u8)ACPI::Structures::MADTEntryType::InterruptSourceOverride) {
            if (entry_length < sizeof(ACPI::Structures::MADTEntries::InterruptSourceOverride))
                return EINVAL;
            auto* interrupt_override_entry = reinterpret_cast<ACPI::Structures::MADTEntries::InterruptSourceOverride const*>(madt_entry);
            u32 global_system_interrupt = 0;
            ByteReader::load<u32>(reinterpret_cast<u8 const*>(&interrupt_override_entry->global_system_interrupt), global_system_interrupt);
            u16 flags = 0;
            ByteReader::load<u16>(reinterpret_cast<u8 const*>(&interrupt_override_entry->flags), flags);
            if (interrupt_override_entry->bus != 0 || interrupt_override_entry->source > 15
                || (flags & 0xfff0) != 0 || (flags & 0b11) == 0b10 || ((flags >> 2) & 0b11) == 0b10)
                return EINVAL;
            TRY(m_isa_interrupt_overrides.try_empend(
                interrupt_override_entry->bus,
                interrupt_override_entry->source,
                global_system_interrupt,
                flags));

            dbgln("Interrupts: Overriding INT {:#x} with GSI {}, for bus {:#x}",
                interrupt_override_entry->source,
                global_system_interrupt,
                interrupt_override_entry->bus);
        }
        madt_entry = reinterpret_cast<ACPI::Structures::MADTEntryHeader*>(reinterpret_cast<u8*>(madt_entry) + entry_length);
        entries_length -= entry_length;
        entry_index++;
    }

    for (size_t index = 0; index < m_isa_interrupt_overrides.size(); ++index) {
        auto const& override = m_isa_interrupt_overrides[index];
        for (size_t previous = 0; previous < index; ++previous) {
            if (m_isa_interrupt_overrides[previous].source() == override.source())
                return EINVAL;
        }

        bool gsi_is_covered = false;
        auto gsi = static_cast<u64>(override.gsi());
        for (auto const& controller : m_interrupt_controllers) {
            if (controller->type() != IRQControllerType::i82093AA)
                continue;
            auto range_start = static_cast<u64>(controller->gsi_base());
            auto range_end = range_start + controller->interrupt_vectors_count();
            if (gsi >= range_start && gsi < range_end) {
                gsi_is_covered = true;
                break;
            }
        }
        if (!gsi_is_covered)
            return EINVAL;
    }

    // Every legacy ISA source must resolve to a GSI owned by one of the
    // discovered IOAPICs. Otherwise driver IRQ registration would later fail
    // when the PIC has already been disabled.
    for (u8 source_irq = 0; source_irq < 16; ++source_irq) {
        u64 gsi = source_irq;
        for (auto const& override : m_isa_interrupt_overrides) {
            if (override.source().value() == source_irq) {
                gsi = override.gsi();
                break;
            }
        }
        bool gsi_is_covered = false;
        for (auto const& controller : m_interrupt_controllers) {
            if (controller->type() != IRQControllerType::i82093AA)
                continue;
            auto range_start = static_cast<u64>(controller->gsi_base());
            auto range_end = range_start + controller->interrupt_vectors_count();
            if (gsi >= range_start && gsi < range_end) {
                gsi_is_covered = true;
                break;
            }
        }
        if (!gsi_is_covered)
            return EINVAL;
    }
    return {};
}

}

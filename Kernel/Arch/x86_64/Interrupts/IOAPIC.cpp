/*
 * Copyright (c) 2020, Liav A. <liavalb@hotmail.co.il>
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#include <AK/Optional.h>
#include <Kernel/Arch/x86_64/InterruptManagement.h>
#include <Kernel/Arch/x86_64/Interrupts/APIC.h>
#include <Kernel/Arch/x86_64/Interrupts/IOAPIC.h>
#include <Kernel/Arch/x86_64/ProcessorInfo.h>
#include <Kernel/Debug.h>
#include <Kernel/Interrupts/InterruptDisabler.h>
#include <Kernel/Sections.h>

#define IOAPIC_REDIRECTION_ENTRY_OFFSET 0x10
namespace Kernel {
enum DeliveryMode {
    Normal = 0,
    LowPriority = 1,
    SMI = 2,
    NMI = 3,
    INIT = 4,
    External = 7
};

UNMAP_AFTER_INIT ErrorOr<NonnullLockRefPtr<IOAPIC>> IOAPIC::create(PhysicalAddress address, u32 gsi_base)
{
    if (address.is_null() || address.offset_in_page() != 0)
        return EINVAL;

    auto regs_or_error = Memory::map_typed_writable<ioapic_mmio_regs>(address);
    if (regs_or_error.is_error())
        return regs_or_error.release_error();
    auto regs = regs_or_error.release_value();

    // The IOAPIC version register has an 8-bit version and an 8-bit maximum
    // redirection-entry index. Reject reserved bits and absent/unresponsive
    // MMIO instead of trusting them as an arbitrarily large register count.
    regs->select = 0x1;
    auto version_register = regs->window;
    auto version = static_cast<u8>(version_register & 0xff);
    auto maximum_redirection_entry = static_cast<u8>((version_register >> 16) & 0xff);
    if (version == 0 || version == 0xff || (version_register & 0xff00ff00u) != 0)
        return EINVAL;

    auto redirection_entries_count = static_cast<size_t>(maximum_redirection_entry) + 1;
    if (gsi_base > (~0u - static_cast<u32>(redirection_entries_count - 1)))
        return EINVAL;

    return adopt_nonnull_lock_ref_or_enomem(new (nothrow) IOAPIC(address, gsi_base, move(regs), version, redirection_entries_count));
}

UNMAP_AFTER_INIT IOAPIC::IOAPIC(PhysicalAddress address, u32 gsi_base, Memory::TypedMapping<ioapic_mmio_regs>&& regs, u8 version, size_t redirection_entries_count)
    : m_address(address)
    , m_regs(move(regs))
    , m_gsi_base(gsi_base)
    , m_id((read_register(0x0) >> 24) & 0xFF)
    , m_version(version)
    , m_redirection_entries_count(redirection_entries_count)
{
    InterruptDisabler disabler;
    dmesgln("IOAPIC ID: {:#x}", m_id);
    dmesgln("IOAPIC Version: {:#x}, redirection entries: {}", m_version, m_redirection_entries_count);
    dmesgln("IOAPIC Arbitration ID {:#x}", read_register(0x2));
    mask_all_redirection_entries();
}

UNMAP_AFTER_INIT void IOAPIC::initialize()
{
}

u64 IOAPIC::global_system_interrupt_for_irq(InterruptNumber irq) const
{
    for (auto const& override : InterruptManagement::the().isa_overrides()) {
        if (override.source() == irq)
            return override.gsi();
    }
    return irq.value();
}

void IOAPIC::map_interrupt_redirection(InterruptNumber interrupt_vector)
{
    InterruptDisabler disabler;
    auto gsi = global_system_interrupt_for_irq(interrupt_vector);
    auto gsi_end = static_cast<u64>(gsi_base()) + interrupt_vectors_count();
    VERIFY(gsi >= gsi_base() && gsi < gsi_end);

    for (auto redirection_override : InterruptManagement::the().isa_overrides()) {
        if (redirection_override.source() != interrupt_vector)
            continue;
        auto override_gsi = gsi;
        bool active_low = false;
        // See https://uefi.org/specs/ACPI/6.5/05_ACPI_Software_Programming_Model.html#interrupt-source-override-structure
        // to learn more about Interrupt Overriding Flags.
        switch ((redirection_override.flags() & 0b11)) {
        case 0:
            active_low = false;
            break;
        case 1:
            active_low = false;
            break;
        case 2:
            dmesgln("IOAPIC: Reserved polarity flags for IRQ {}; using conforming polarity", redirection_override.source());
            active_low = false;
            break;
        case 3:
            active_low = true;
            break;
        }

        bool trigger_level_mode = false;
        // See https://uefi.org/specs/ACPI/6.5/05_ACPI_Software_Programming_Model.html#interrupt-source-override-structure
        // to learn more about Interrupt Overriding Flags.
        switch (((redirection_override.flags() >> 2) & 0b11)) {
        case 0:
            trigger_level_mode = false;
            break;
        case 1:
            trigger_level_mode = false;
            break;
        case 2:
            dmesgln("IOAPIC: Reserved trigger-mode flags for IRQ {}; using conforming edge mode", redirection_override.source());
            trigger_level_mode = false;
            break;
        case 3:
            trigger_level_mode = true;
            break;
        }
        configure_redirection_entry(redirection_override.gsi() - gsi_base(), InterruptManagement::acquire_mapped_interrupt_number(redirection_override.source()) + IRQ_VECTOR_BASE, DeliveryMode::Normal, false, active_low, trigger_level_mode, true, Processor::by_id(0).info().apic_id());
        return;
    }
    isa_identity_map(static_cast<size_t>(gsi));
}

void IOAPIC::isa_identity_map(size_t index)
{
    InterruptDisabler disabler;
    configure_redirection_entry(index - gsi_base(), InterruptManagement::acquire_mapped_interrupt_number(index) + IRQ_VECTOR_BASE, DeliveryMode::Normal, false, false, false, true, Processor::by_id(0).info().apic_id());
}

bool IOAPIC::is_enabled() const
{
    return !is_hard_disabled();
}

void IOAPIC::spurious_eoi(GenericInterruptHandler const& handler) const
{
    InterruptDisabler disabler;
    VERIFY(handler.type() == HandlerType::SpuriousInterruptHandler);
    VERIFY(handler.interrupt_number() == APIC::spurious_interrupt_vector());
    dbgln("IOAPIC: Spurious interrupt");
}

void IOAPIC::reset_all_redirection_entries() const
{
    InterruptDisabler disabler;
    for (size_t index = 0; index < m_redirection_entries_count; index++)
        reset_redirection_entry(index);
}

void IOAPIC::hard_disable()
{
    InterruptDisabler disabler;
    reset_all_redirection_entries();
    IRQController::hard_disable();
}

void IOAPIC::reset_redirection_entry(size_t index) const
{
    InterruptDisabler disabler;
    configure_redirection_entry(index, 0, 0, false, false, false, true, Processor::by_id(0).info().apic_id());
}

void IOAPIC::configure_redirection_entry(size_t index, InterruptNumber interrupt_vector, u8 delivery_mode, bool logical_destination, bool active_low, bool trigger_level_mode, bool masked, u8 destination) const
{
    InterruptDisabler disabler;
    SpinlockLocker locker(m_register_lock);
    VERIFY(index < m_redirection_entries_count);
    u32 redirection_entry1 = interrupt_vector.value() | (delivery_mode & 0b111) << 8 | logical_destination << 11 | active_low << 13 | trigger_level_mode << 15 | masked << 16;
    u32 redirection_entry2 = destination << 24;
    write_register_locked((index << 1) + IOAPIC_REDIRECTION_ENTRY_OFFSET, redirection_entry1);

    if constexpr (IOAPIC_DEBUG)
        dbgln("IOAPIC Value: {:#x}", read_register_locked((index << 1) + IOAPIC_REDIRECTION_ENTRY_OFFSET));

    write_register_locked((index << 1) + IOAPIC_REDIRECTION_ENTRY_OFFSET + 1, redirection_entry2);

    if constexpr (IOAPIC_DEBUG)
        dbgln("IOAPIC Value: {:#x}", read_register_locked((index << 1) + 0x11));
}

void IOAPIC::mask_all_redirection_entries() const
{
    InterruptDisabler disabler;
    for (size_t index = 0; index < m_redirection_entries_count; index++)
        mask_redirection_entry(index);
}

void IOAPIC::mask_redirection_entry(u8 index) const
{
    InterruptDisabler disabler;
    SpinlockLocker locker(m_register_lock);
    VERIFY(index < m_redirection_entries_count);
    u32 redirection_entry = read_register_locked((index << 1) + IOAPIC_REDIRECTION_ENTRY_OFFSET);
    if (redirection_entry & (1 << 16))
        return;
    write_register_locked((index << 1) + IOAPIC_REDIRECTION_ENTRY_OFFSET, redirection_entry | (1 << 16));
}

bool IOAPIC::is_redirection_entry_masked(u8 index) const
{
    InterruptDisabler disabler;
    SpinlockLocker locker(m_register_lock);
    VERIFY(index < m_redirection_entries_count);
    return (read_register_locked((index << 1) + IOAPIC_REDIRECTION_ENTRY_OFFSET) & (1 << 16)) != 0;
}

void IOAPIC::unmask_redirection_entry(u8 index) const
{
    InterruptDisabler disabler;
    SpinlockLocker locker(m_register_lock);
    VERIFY(index < m_redirection_entries_count);
    u32 redirection_entry = read_register_locked((index << 1) + IOAPIC_REDIRECTION_ENTRY_OFFSET);
    if (!(redirection_entry & (1 << 16)))
        return;
    write_register_locked((index << 1) + IOAPIC_REDIRECTION_ENTRY_OFFSET, redirection_entry & ~(1 << 16));
}

bool IOAPIC::is_vector_enabled(InterruptNumber interrupt_vector) const
{
    InterruptDisabler disabler;
    auto gsi = global_system_interrupt_for_irq(interrupt_vector);
    auto gsi_end = static_cast<u64>(gsi_base()) + interrupt_vectors_count();
    if (gsi < gsi_base() || gsi >= gsi_end)
        return false;
    auto redirection_index = static_cast<u8>(gsi - gsi_base());
    return !is_hard_disabled() && !is_redirection_entry_masked(redirection_index);
}

u8 IOAPIC::read_redirection_entry_vector(u8 index) const
{
    InterruptDisabler disabler;
    SpinlockLocker locker(m_register_lock);
    VERIFY(index < m_redirection_entries_count);
    return (read_register_locked((index << 1) + IOAPIC_REDIRECTION_ENTRY_OFFSET) & 0xFF);
}

Optional<int> IOAPIC::find_redirection_entry_by_vector(InterruptNumber vector) const
{
    InterruptDisabler disabler;
    for (size_t index = 0; index < m_redirection_entries_count; index++) {
        if (read_redirection_entry_vector(index) == (InterruptManagement::acquire_mapped_interrupt_number(vector) + IRQ_VECTOR_BASE))
            return index;
    }
    return {};
}

void IOAPIC::disable(GenericInterruptHandler const& handler)
{
    InterruptDisabler disabler;
    VERIFY(!is_hard_disabled());
    InterruptNumber interrupt_vector = handler.interrupt_number();
    auto gsi = global_system_interrupt_for_irq(interrupt_vector);
    auto gsi_end = static_cast<u64>(gsi_base()) + interrupt_vectors_count();
    VERIFY(gsi >= gsi_base() && gsi < gsi_end);
    auto found_index = find_redirection_entry_by_vector(interrupt_vector);
    if (!found_index.has_value()) {
        map_interrupt_redirection(interrupt_vector);
        found_index = find_redirection_entry_by_vector(interrupt_vector);
    }
    VERIFY(found_index.has_value());
    mask_redirection_entry(found_index.value());
}

void IOAPIC::enable(GenericInterruptHandler const& handler)
{
    InterruptDisabler disabler;
    VERIFY(!is_hard_disabled());
    InterruptNumber interrupt_vector = handler.interrupt_number();
    auto gsi = global_system_interrupt_for_irq(interrupt_vector);
    auto gsi_end = static_cast<u64>(gsi_base()) + interrupt_vectors_count();
    VERIFY(gsi >= gsi_base() && gsi < gsi_end);
    auto found_index = find_redirection_entry_by_vector(interrupt_vector);
    if (!found_index.has_value()) {
        map_interrupt_redirection(interrupt_vector);
        found_index = find_redirection_entry_by_vector(interrupt_vector);
    }
    VERIFY(found_index.has_value());
    unmask_redirection_entry(found_index.value());
}

void IOAPIC::eoi(GenericInterruptHandler const& handler) const
{
    InterruptDisabler disabler;
    VERIFY(!is_hard_disabled());
    auto gsi = global_system_interrupt_for_irq(handler.interrupt_number());
    auto gsi_end = static_cast<u64>(gsi_base()) + interrupt_vectors_count();
    VERIFY(gsi >= gsi_base() && gsi < gsi_end);
    VERIFY(handler.type() != HandlerType::SpuriousInterruptHandler);
    APIC::the().eoi();
}

void IOAPIC::write_register_locked(u32 index, u32 value) const
{
    m_regs->select = index;
    m_regs->window = value;
    dbgln_if(IOAPIC_DEBUG, "IOAPIC Writing, Value {:#x} @ offset {:#x}", (u32)m_regs->window, (u32)m_regs->select);
}

u32 IOAPIC::read_register_locked(u32 index) const
{
    m_regs->select = index;
    dbgln_if(IOAPIC_DEBUG, "IOAPIC Reading, Value {:#x} @ offset {:#x}", (u32)m_regs->window, (u32)m_regs->select);
    return m_regs->window;
}

void IOAPIC::write_register(u32 index, u32 value) const
{
    InterruptDisabler disabler;
    SpinlockLocker locker(m_register_lock);
    write_register_locked(index, value);
}

u32 IOAPIC::read_register(u32 index) const
{
    InterruptDisabler disabler;
    SpinlockLocker locker(m_register_lock);
    return read_register_locked(index);
}

}

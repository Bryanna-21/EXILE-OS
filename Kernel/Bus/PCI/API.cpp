/*
 * Copyright (c) 2021, Liav A. <liavalb@hotmail.co.il>
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#include <Kernel/Bus/PCI/API.h>
#include <Kernel/Bus/PCI/Access.h>
#include <Kernel/Sections.h>

namespace Kernel::PCI {

void write8_locked(DeviceIdentifier const& identifier, PCI::RegisterOffset field, u8 value)
{
    VERIFY(identifier.operation_lock().is_locked());
    Access::the().write8_field(identifier, to_underlying(field), value);
}
void write16_locked(DeviceIdentifier const& identifier, PCI::RegisterOffset field, u16 value)
{
    VERIFY(identifier.operation_lock().is_locked());
    Access::the().write16_field(identifier, to_underlying(field), value);
}
void write32_locked(DeviceIdentifier const& identifier, PCI::RegisterOffset field, u32 value)
{
    VERIFY(identifier.operation_lock().is_locked());
    Access::the().write32_field(identifier, to_underlying(field), value);
}

u8 read8_locked(DeviceIdentifier const& identifier, PCI::RegisterOffset field)
{
    VERIFY(identifier.operation_lock().is_locked());
    return Access::the().read8_field(identifier, to_underlying(field));
}
u16 read16_locked(DeviceIdentifier const& identifier, PCI::RegisterOffset field)
{
    VERIFY(identifier.operation_lock().is_locked());
    return Access::the().read16_field(identifier, to_underlying(field));
}
u32 read32_locked(DeviceIdentifier const& identifier, PCI::RegisterOffset field)
{
    VERIFY(identifier.operation_lock().is_locked());
    return Access::the().read32_field(identifier, to_underlying(field));
}

ErrorOr<void> enumerate(Function<void(DeviceIdentifier const&)> callback)
{
    return Access::the().fast_enumerate(callback);
}

HardwareID get_hardware_id(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    return { read16_locked(identifier, PCI::RegisterOffset::VENDOR_ID), read16_locked(identifier, PCI::RegisterOffset::DEVICE_ID) };
}

void enable_io_space(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    write16_locked(identifier, PCI::RegisterOffset::COMMAND, read16_locked(identifier, PCI::RegisterOffset::COMMAND) | (1 << 0));
}
void disable_io_space(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    write16_locked(identifier, PCI::RegisterOffset::COMMAND, read16_locked(identifier, PCI::RegisterOffset::COMMAND) & ~(1 << 0));
}

void enable_memory_space(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    write16_locked(identifier, PCI::RegisterOffset::COMMAND, read16_locked(identifier, PCI::RegisterOffset::COMMAND) | (1 << 1));
}
void disable_memory_space(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    write16_locked(identifier, PCI::RegisterOffset::COMMAND, read16_locked(identifier, PCI::RegisterOffset::COMMAND) & ~(1 << 1));
}

bool is_io_space_enabled(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    return (read16_locked(identifier, PCI::RegisterOffset::COMMAND) & 1) != 0;
}

void enable_interrupt_line(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    write16_locked(identifier, PCI::RegisterOffset::COMMAND, read16_locked(identifier, PCI::RegisterOffset::COMMAND) & ~(1 << 10));
}

void disable_interrupt_line(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    write16_locked(identifier, PCI::RegisterOffset::COMMAND, read16_locked(identifier, PCI::RegisterOffset::COMMAND) | 1 << 10);
}

u32 get_BAR0(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    return read32_locked(identifier, PCI::RegisterOffset::BAR0);
}

u32 get_BAR1(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    return read32_locked(identifier, PCI::RegisterOffset::BAR1);
}

u32 get_BAR2(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    return read32_locked(identifier, PCI::RegisterOffset::BAR2);
}

u32 get_BAR3(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    return read32_locked(identifier, PCI::RegisterOffset::BAR3);
}

u32 get_BAR4(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    return read32_locked(identifier, PCI::RegisterOffset::BAR4);
}

u32 get_BAR5(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    return read32_locked(identifier, PCI::RegisterOffset::BAR5);
}

u32 get_BAR(DeviceIdentifier const& identifier, HeaderType0BaseRegister pci_bar)
{
    VERIFY(to_underlying(pci_bar) <= 5);
    switch (to_underlying(pci_bar)) {
    case 0:
        return get_BAR0(identifier);
    case 1:
        return get_BAR1(identifier);
    case 2:
        return get_BAR2(identifier);
    case 3:
        return get_BAR3(identifier);
    case 4:
        return get_BAR4(identifier);
    case 5:
        return get_BAR5(identifier);
    default:
        VERIFY_NOT_REACHED();
    }
}

BARSpaceType get_BAR_space_type(u32 pci_bar_value)
{
    // Note: For IO space, bit 0 is set to 1.
    if (pci_bar_value & (1 << 0))
        return BARSpaceType::IOSpace;
    auto memory_space_type = (pci_bar_value >> 1) & 0b11;
    switch (memory_space_type) {
    case 0:
        return BARSpaceType::Memory32BitSpace;
    case 1:
        return BARSpaceType::Memory16BitSpace;
    case 2:
        return BARSpaceType::Memory64BitSpace;
    default:
        return BARSpaceType::Invalid;
    }
}

void enable_bus_mastering(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    auto value = read16_locked(identifier, PCI::RegisterOffset::COMMAND);
    // Bus Master Enable is independent of I/O Space Enable and Memory Space
    // Enable. Do not silently turn on a device's I/O BAR decoding here.
    value |= (1 << 2);
    write16_locked(identifier, PCI::RegisterOffset::COMMAND, value);
}

void disable_bus_mastering(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());
    auto value = read16_locked(identifier, PCI::RegisterOffset::COMMAND);
    value &= ~(1 << 2);
    write16_locked(identifier, PCI::RegisterOffset::COMMAND, value);
}

static void write8_offsetted(DeviceIdentifier const& identifier, u32 field, u8 value)
{
    VERIFY(identifier.operation_lock().is_locked());
    Access::the().write8_field(identifier, field, value);
}
static void write16_offsetted(DeviceIdentifier const& identifier, u32 field, u16 value)
{
    VERIFY(identifier.operation_lock().is_locked());
    Access::the().write16_field(identifier, field, value);
}
static void write32_offsetted(DeviceIdentifier const& identifier, u32 field, u32 value)
{
    VERIFY(identifier.operation_lock().is_locked());
    Access::the().write32_field(identifier, field, value);
}
static u8 read8_offsetted(DeviceIdentifier const& identifier, u32 field)
{
    VERIFY(identifier.operation_lock().is_locked());
    return Access::the().read8_field(identifier, field);
}
static u16 read16_offsetted(DeviceIdentifier const& identifier, u32 field)
{
    VERIFY(identifier.operation_lock().is_locked());
    return Access::the().read16_field(identifier, field);
}
static u32 read32_offsetted(DeviceIdentifier const& identifier, u32 field)
{
    VERIFY(identifier.operation_lock().is_locked());
    return Access::the().read32_field(identifier, field);
}

static constexpr u64 bar_size_from_32_bit_mask(u32 mask, u32 address_mask)
{
    u32 masked_address = mask & address_mask;
    if (masked_address == 0)
        return 0;
    return (static_cast<u64>(~masked_address) & 0xffffffffull) + 1;
}

static constexpr u64 bar_size_from_16_bit_mask(u32 mask)
{
    u32 masked_address = mask & 0x000ffff0u;
    if (masked_address == 0)
        return 0;
    return (static_cast<u64>(~masked_address) & 0x000fffffull) + 1;
}

static constexpr u64 bar_size_from_64_bit_mask(u32 low_mask, u32 high_mask)
{
    u64 masked_address = (static_cast<u64>(high_mask) << 32) | (low_mask & static_cast<u32>(BAR_ADDRESS_MASK));
    if (masked_address == 0)
        return 0;
    return ~masked_address + 1;
}

static_assert(bar_size_from_32_bit_mask(0xff000000u, 0xfffffff0u) == 0x01000000ull);
static_assert(bar_size_from_32_bit_mask(0x00000000u, 0xfffffff0u) == 0);
static_assert(bar_size_from_16_bit_mask(0x000f0000u) == 0x00010000ull);
static_assert(bar_size_from_16_bit_mask(0) == 0);
static_assert(bar_size_from_64_bit_mask(0x00000004u, 0xfffffffeu) == 0x200000000ull);
static_assert(bar_size_from_64_bit_mask(0, 0) == 0);

static bool is_upper_half_of_64_bit_bar(DeviceIdentifier const& identifier, HeaderType0BaseRegister pci_bar)
{
    if (pci_bar == HeaderType0BaseRegister::BAR0)
        return false;
    auto previous_field = to_underlying(PCI::RegisterOffset::BAR0) + ((to_underlying(pci_bar) - 1) << 2);
    auto previous_bar = read32_offsetted(identifier, previous_field);
    return (previous_bar & 1u) == 0 && ((previous_bar >> 1) & 0b11u) == 0b10u;
}

size_t get_BAR_space_size(DeviceIdentifier const& identifier, HeaderType0BaseRegister pci_bar)
{
    SpinlockLocker locker(identifier.operation_lock());
    VERIFY(to_underlying(pci_bar) < 6);
    auto header_type = read8_offsetted(identifier, PCI::RegisterOffset::HEADER_TYPE) & 0x7f;
    HeaderType0BaseRegister maximum_bar;
    if (header_type == 0)
        maximum_bar = HeaderType0BaseRegister::BAR5;
    else if (header_type == 1)
        maximum_bar = HeaderType0BaseRegister::BAR1;
    else if (header_type == 2)
        maximum_bar = HeaderType0BaseRegister::BAR0;
    else
        return 0;
    if (pci_bar > maximum_bar || is_upper_half_of_64_bit_bar(identifier, pci_bar))
        return 0;

    u32 field = to_underlying(PCI::RegisterOffset::BAR0) + (to_underlying(pci_bar) << 2);
    u32 original_low = read32_offsetted(identifier, field);
    auto space_type = get_BAR_space_type(original_low);
    if (space_type == BARSpaceType::Invalid)
        return 0;
    bool is_64_bit = space_type == BARSpaceType::Memory64BitSpace;
    if (is_64_bit && pci_bar == maximum_bar)
        return 0;

    u32 original_high = is_64_bit ? read32_offsetted(identifier, field + sizeof(u32)) : 0;
    u16 original_command = read16_locked(identifier, PCI::RegisterOffset::COMMAND);
    bool is_host_bridge = identifier.class_code().value() == to_underlying(ClassID::Bridge)
        && identifier.subclass_code().value() == 0;
    // Never probe a host bridge BAR: even a temporary all-ones value can disrupt
    // host memory windows, and the platform bridge is managed by its host driver.
    if (is_host_bridge)
        return 0;

    // PCI BAR sizing must not leave the device decoding the all-ones probe value.
    u16 decode_enable = space_type == BARSpaceType::IOSpace ? (1u << 0) : (1u << 1);
    write16_locked(identifier, PCI::RegisterOffset::COMMAND, original_command & ~(decode_enable | (1u << 2)));

    write32_offsetted(identifier, field, 0xffffffffu);
    if (is_64_bit)
        write32_offsetted(identifier, field + sizeof(u32), 0xffffffffu);

    u32 low_mask = read32_offsetted(identifier, field);
    u32 high_mask = is_64_bit ? read32_offsetted(identifier, field + sizeof(u32)) : 0;

    if (is_64_bit)
        write32_offsetted(identifier, field + sizeof(u32), original_high);
    write32_offsetted(identifier, field, original_low);

    write16_locked(identifier, PCI::RegisterOffset::COMMAND, original_command);

    switch (space_type) {
    case BARSpaceType::IOSpace:
        return bar_size_from_32_bit_mask(low_mask, static_cast<u32>(BAR_IO_ADDRESS_MASK));
    case BARSpaceType::Memory16BitSpace:
        return bar_size_from_16_bit_mask(low_mask);
    case BARSpaceType::Memory32BitSpace:
        return bar_size_from_32_bit_mask(low_mask, static_cast<u32>(BAR_ADDRESS_MASK));
    case BARSpaceType::Memory64BitSpace:
        return bar_size_from_64_bit_mask(low_mask, high_mask);
    case BARSpaceType::Invalid:
        return 0;
    }
    VERIFY_NOT_REACHED();
}

size_t get_expansion_rom_space_size(DeviceIdentifier const& identifier)
{
    SpinlockLocker locker(identifier.operation_lock());

    auto header_type = read8_offsetted(identifier, to_underlying(PCI::RegisterOffset::HEADER_TYPE)) & 0x7f;
    u32 field;
    if (header_type == 0)
        field = to_underlying(PCI::RegisterOffset::EXPANSION_ROM_POINTER);
    else if (header_type == 1)
        field = to_underlying(PCI::RegisterOffset::BRIDGE_EXPANSION_ROM_POINTER);
    else
        return 0;

    // Do not probe a host bridge: its resource windows are platform-critical.
    if (identifier.class_code().value() == to_underlying(ClassID::Bridge)
        && identifier.subclass_code().value() == 0)
        return 0;

    auto original_rom_bar = read32_offsetted(identifier, field);
    auto original_command = read16_locked(identifier, PCI::RegisterOffset::COMMAND);

    // Disable memory decoding while the ROM BAR contains the all-ones sizing value.
    write16_locked(identifier, PCI::RegisterOffset::COMMAND, original_command & ~((1u << 1) | (1u << 2)));
    write32_offsetted(identifier, field, 0xffffffffu);
    auto rom_mask = read32_offsetted(identifier, field);
    write32_offsetted(identifier, field, original_rom_bar);
    write16_locked(identifier, PCI::RegisterOffset::COMMAND, original_command);

    // PCI expansion ROM BARs use bits 31:11 for the address; bit 0 is the enable bit.
    rom_mask &= 0xfffff800u;
    if (rom_mask == 0)
        return 0;
    return (static_cast<u64>(~rom_mask) & 0xfffff800ull) + 1;
}

void raw_access(DeviceIdentifier const& identifier, u32 field, size_t access_size, u32 value)
{
    SpinlockLocker locker(identifier.operation_lock());
    VERIFY(access_size != 0);
    if (access_size == 1) {
        write8_offsetted(identifier, field, value);
        return;
    }
    if (access_size == 2) {
        write16_offsetted(identifier, field, value);
        return;
    }
    if (access_size == 4) {
        write32_offsetted(identifier, field, value);
        return;
    }
    VERIFY_NOT_REACHED();
}

u8 Capability::read8(size_t offset) const
{
    auto& identifier = get_device_identifier(m_address);
    SpinlockLocker locker(identifier.operation_lock());
    return read8_offsetted(identifier, m_ptr + offset);
}

u16 Capability::read16(size_t offset) const
{
    auto& identifier = get_device_identifier(m_address);
    SpinlockLocker locker(identifier.operation_lock());
    return read16_offsetted(identifier, m_ptr + offset);
}

u32 Capability::read32(size_t offset) const
{
    auto& identifier = get_device_identifier(m_address);
    SpinlockLocker locker(identifier.operation_lock());
    return read32_offsetted(identifier, m_ptr + offset);
}

void Capability::write8(size_t offset, u8 value) const
{
    auto& identifier = get_device_identifier(m_address);
    SpinlockLocker locker(identifier.operation_lock());
    write8_offsetted(identifier, m_ptr + offset, value);
}

void Capability::write16(size_t offset, u16 value) const
{
    auto& identifier = get_device_identifier(m_address);
    SpinlockLocker locker(identifier.operation_lock());
    write16_offsetted(identifier, m_ptr + offset, value);
}

void Capability::write32(size_t offset, u32 value) const
{
    auto& identifier = get_device_identifier(m_address);
    SpinlockLocker locker(identifier.operation_lock());
    write32_offsetted(identifier, m_ptr + offset, value);
}

DeviceIdentifier const& get_device_identifier(Address address)
{
    return Access::the().get_device_identifier(address);
}

ErrorOr<PhysicalAddress> translate_bus_address_to_host_address(DeviceIdentifier const& identifier, BARSpaceType address_space_type, u64 bus_address)
{
    return Access::the().translate_bus_address_to_host_address(identifier, address_space_type, bus_address);
}

}

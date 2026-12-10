/*
 * Copyright (c) 2023, Liav A. <liavalb@hotmail.co.il>
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#include <Kernel/Firmware/ACPI/Definitions.h>
#include <Kernel/Firmware/ACPI/StaticParsing.h>
#include <Kernel/Library/StdLib.h>
#include <Kernel/Memory/TypedMapping.h>

#if ARCH(X86_64)
#    include <Kernel/Arch/x86_64/Firmware/ACPI.h>
#endif

namespace Kernel::ACPI::StaticParsing {

static constexpr size_t MAX_ACPI_TABLE_LENGTH = 64 * 1024 * 1024;
static constexpr size_t MAX_RSDP_LENGTH = 4096;

static bool checksum_is_valid(u8 const* bytes, size_t length)
{
    u8 checksum = 0;
    for (size_t i = 0; i < length; ++i)
        checksum += bytes[i];
    return checksum == 0;
}

static bool is_valid_sdt_length(u32 length)
{
    return length >= sizeof(Structures::SDTHeader) && length <= MAX_ACPI_TABLE_LENGTH;
}

static bool validate_madt_entries(u8 const* table, size_t table_length)
{
    if (table_length < sizeof(Structures::MADT))
        return false;

    auto remaining = table_length - sizeof(Structures::MADT);
    auto* entry = reinterpret_cast<Structures::MADTEntryHeader const*>(table + sizeof(Structures::MADT));
    while (remaining > 0) {
        if (remaining < sizeof(Structures::MADTEntryHeader))
            return false;

        auto entry_length = static_cast<size_t>(entry->length);
        if (entry_length < sizeof(Structures::MADTEntryHeader) || entry_length > remaining)
            return false;

        switch (static_cast<Structures::MADTEntryType>(entry->type)) {
        case Structures::MADTEntryType::LocalAPIC:
            if (entry_length < sizeof(Structures::MADTEntries::ProcessorLocalAPIC))
                return false;
            break;
        case Structures::MADTEntryType::IOAPIC:
            if (entry_length < sizeof(Structures::MADTEntries::IOAPIC))
                return false;
            break;
        case Structures::MADTEntryType::InterruptSourceOverride:
            if (entry_length < sizeof(Structures::MADTEntries::InterruptSourceOverride))
                return false;
            break;
        case Structures::MADTEntryType::Local_x2APIC:
            if (entry_length < sizeof(Structures::MADTEntries::ProcessorLocalX2APIC))
                return false;
            break;
        case Structures::MADTEntryType::LocalAPIC_Address_Override:
            if (entry_length != sizeof(Structures::MADTEntries::LocalAPICAddressOverride))
                return false;
            break;
        default:
            break;
        }

        remaining -= entry_length;
        entry = reinterpret_cast<Structures::MADTEntryHeader const*>(reinterpret_cast<u8 const*>(entry) + entry_length);
    }

    return true;
}

Optional<PhysicalAddress> find_rsdp()
{
    Optional<PhysicalAddress> rsdp;
    if (!g_boot_info.acpi_rsdp_paddr.is_null())
        rsdp = g_boot_info.acpi_rsdp_paddr;

#if ARCH(X86_64)
    if (!rsdp.has_value() && g_boot_info.boot_method == BootMethod::Multiboot1)
        rsdp = StaticParsing::find_rsdp_in_ia_pc_specific_memory_locations();
#endif

    return rsdp;
}

static bool match_table_signature(PhysicalAddress table_address, StringView signature)
{
    VERIFY(signature.length() == 4);

    auto header_or_error = Memory::map_typed<Structures::SDTHeader>(table_address);
    if (header_or_error.is_error())
        return false;

    auto const& header = header_or_error.value();
    if (memcmp(header->sig, signature.characters_without_null_termination(), 4) != 0)
        return false;

    auto length = header->length;
    if (!is_valid_sdt_length(length))
        return false;

    auto table_or_error = Memory::map_typed<u8 const>(table_address, length);
    if (table_or_error.is_error())
        return false;

    auto* table_bytes = table_or_error.value().ptr();
    if (!checksum_is_valid(table_bytes, length))
        return false;
    if (signature == "APIC"sv && !validate_madt_entries(table_bytes, length))
        return false;
    if (signature == "MCFG"sv) {
        if (length < sizeof(Structures::MCFG))
            return false;
        if ((length - sizeof(Structures::MCFG)) % sizeof(Structures::PCI_MMIO_Descriptor) != 0)
            return false;
    }
    if (signature == "FACP"sv) {
        constexpr auto flags_end = __builtin_offsetof(Structures::FADT, flags) + sizeof(u32);
        if (length < flags_end)
            return false;

        auto const* fadt = reinterpret_cast<Structures::FADT const*>(table_bytes);
        if (fadt->flags & static_cast<u32>(FADTFlags::FeatureFlags::RESET_REG_SUPPORTED)) {
            constexpr auto reset_register_end = __builtin_offsetof(Structures::FADT, reset_reg) + sizeof(Structures::GenericAddressStructure) + sizeof(u8);
            if (length < reset_register_end)
                return false;
        }
    }
    return true;
}

ErrorOr<Optional<PhysicalAddress>> search_table_in_xsdt(PhysicalAddress xsdt_address, StringView signature)
{
    VERIFY(signature.length() == 4);

    auto header = TRY(Memory::map_typed<Structures::SDTHeader>(xsdt_address));
    auto length = header->length;
    if (memcmp(header->sig, "XSDT", 4) != 0 || !is_valid_sdt_length(length))
        return Optional<PhysicalAddress> {};

    auto entries_length = length - sizeof(Structures::SDTHeader);
    if (entries_length % sizeof(u64) != 0)
        return Optional<PhysicalAddress> {};

    auto xsdt = TRY(Memory::map_typed<Structures::XSDT>(xsdt_address, length));
    if (!checksum_is_valid(reinterpret_cast<u8 const*>(xsdt.ptr()), length))
        return Optional<PhysicalAddress> {};

    auto entry_count = entries_length / sizeof(u64);
    for (size_t i = 0; i < entry_count; ++i) {
        auto table_address = PhysicalAddress(static_cast<PhysicalPtr>(xsdt->table_ptrs[i]));
        if (match_table_signature(table_address, signature))
            return table_address;
    }
    return Optional<PhysicalAddress> {};
}

ErrorOr<Optional<PhysicalAddress>> find_table(PhysicalAddress rsdp_address, StringView signature)
{
    VERIFY(signature.length() == 4);

    auto rsdp_base = TRY(Memory::map_typed<Structures::RSDPDescriptor>(rsdp_address));
    if (memcmp(rsdp_base->sig, "RSD PTR ", 8) != 0
        || !checksum_is_valid(reinterpret_cast<u8 const*>(rsdp_base.ptr()), sizeof(Structures::RSDPDescriptor)))
        return Optional<PhysicalAddress> {};

    if (rsdp_base->revision == 0)
        return search_table_in_rsdt(PhysicalAddress(rsdp_base->rsdt_ptr), signature);

    if (rsdp_base->revision < 2)
        return Optional<PhysicalAddress> {};

    auto rsdp = TRY(Memory::map_typed<Structures::RSDPDescriptor20>(rsdp_address));
    auto length = rsdp->length;
    if (length < sizeof(Structures::RSDPDescriptor20) || length > MAX_RSDP_LENGTH)
        return Optional<PhysicalAddress> {};

    auto extended_rsdp = TRY(Memory::map_typed<u8 const>(rsdp_address, length));
    if (!checksum_is_valid(extended_rsdp.ptr(), length))
        return Optional<PhysicalAddress> {};

    if (rsdp->xsdt_ptr != 0)
        return search_table_in_xsdt(PhysicalAddress(rsdp->xsdt_ptr), signature);
    return search_table_in_rsdt(PhysicalAddress(rsdp->base.rsdt_ptr), signature);
}

ErrorOr<Optional<PhysicalAddress>> search_table_in_rsdt(PhysicalAddress rsdt_address, StringView signature)
{
    VERIFY(signature.length() == 4);

    auto header = TRY(Memory::map_typed<Structures::SDTHeader>(rsdt_address));
    auto length = header->length;
    if (memcmp(header->sig, "RSDT", 4) != 0 || !is_valid_sdt_length(length))
        return Optional<PhysicalAddress> {};

    auto entries_length = length - sizeof(Structures::SDTHeader);
    if (entries_length % sizeof(u32) != 0)
        return Optional<PhysicalAddress> {};

    auto rsdt = TRY(Memory::map_typed<Structures::RSDT>(rsdt_address, length));
    if (!checksum_is_valid(reinterpret_cast<u8 const*>(rsdt.ptr()), length))
        return Optional<PhysicalAddress> {};

    auto entry_count = entries_length / sizeof(u32);
    for (size_t i = 0; i < entry_count; ++i) {
        auto table_address = PhysicalAddress(static_cast<PhysicalPtr>(rsdt->table_ptrs[i]));
        if (match_table_signature(table_address, signature))
            return table_address;
    }
    return Optional<PhysicalAddress> {};
}

}

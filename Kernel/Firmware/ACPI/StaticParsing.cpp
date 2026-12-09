/*
 * Copyright (c) 2023, Liav A. <liavalb@hotmail.co.il>
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#include <AK/ByteReader.h>
#include <Kernel/Firmware/ACPI/Definitions.h>
#include <Kernel/Firmware/ACPI/StaticParsing.h>
#include <Kernel/Library/StdLib.h>
#include <Kernel/Memory/TypedMapping.h>

#if ARCH(X86_64)
#    include <Kernel/Arch/x86_64/Firmware/ACPI.h>
#endif

namespace Kernel::ACPI::StaticParsing {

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

static constexpr size_t MAX_ACPI_TABLE_LENGTH = 1u << 20;

static bool checksum_valid(u8 const* data, size_t length)
{
    u8 checksum = 0;
    for (size_t i = 0; i < length; ++i)
        checksum += data[i];
    return checksum == 0;
}

static bool match_table_signature(PhysicalAddress table_address, StringView signature)
{
    VERIFY(signature.length() == 4);

    auto header_or_error = Memory::map_typed<Structures::SDTHeader>(table_address);
    if (header_or_error.is_error())
        return false;
    auto header = header_or_error.release_value();

    if (memcmp(header->signature, signature.characters_without_null_termination(), 4) != 0)
        return false;
    if (header->length < sizeof(Structures::SDTHeader) || header->length > MAX_ACPI_TABLE_LENGTH)
        return false;

    auto table_or_error = Memory::map_typed<u8 const>(table_address, header->length);
    if (table_or_error.is_error())
        return false;
    auto table = table_or_error.release_value();
    return checksum_valid(table.ptr(), header->length);
}

ErrorOr<Optional<PhysicalAddress>> search_table_in_xsdt(PhysicalAddress xsdt_address, StringView signature)
{
    VERIFY(signature.length() == 4);

    auto header = TRY(Memory::map_typed<Structures::SDTHeader>(xsdt_address));
    auto length = header->length;
    if (length < sizeof(Structures::SDTHeader) || length > MAX_ACPI_TABLE_LENGTH)
        return Error::from_errno(EINVAL);
    auto entries_length = length - sizeof(Structures::SDTHeader);
    if (entries_length % sizeof(u64) != 0)
        return Error::from_errno(EINVAL);

    auto xsdt = TRY(Memory::map_typed<Structures::XSDT>(xsdt_address, length));
    if (memcmp(xsdt->h.signature, "XSDT", 4) != 0 || !checksum_valid(reinterpret_cast<u8 const*>(xsdt.ptr()), length))
        return Error::from_errno(EINVAL);

    auto entries_count = entries_length / sizeof(u64);
    for (size_t i = 0; i < entries_count; ++i) {
        auto table_address = xsdt->table_ptrs[i];
        if (table_address && match_table_signature(PhysicalAddress((PhysicalPtr)table_address), signature))
            return PhysicalAddress((PhysicalPtr)table_address);
    }
    return Optional<PhysicalAddress> {};
}

ErrorOr<Optional<PhysicalAddress>> find_table(PhysicalAddress rsdp_address, StringView signature)
{
    VERIFY(signature.length() == 4);

    auto rsdp_base = TRY(Memory::map_typed<Structures::RSDPDescriptor>(rsdp_address));
    if (memcmp(rsdp_base->sig, "RSD PTR ", 8) != 0 || !checksum_valid(reinterpret_cast<u8 const*>(rsdp_base.ptr()), sizeof(Structures::RSDPDescriptor)))
        return Error::from_errno(EINVAL);

    if (rsdp_base->revision == 0)
        return search_table_in_rsdt(PhysicalAddress(rsdp_base->rsdt_ptr), signature);

    if (rsdp_base->revision >= 2) {
        auto rsdp = TRY(Memory::map_typed<Structures::RSDPDescriptor20>(rsdp_address));
        if (rsdp->length < sizeof(Structures::RSDPDescriptor20) || rsdp->length > MAX_ACPI_TABLE_LENGTH)
            return Error::from_errno(EINVAL);

        auto full_rsdp = TRY(Memory::map_typed<u8 const>(rsdp_address, rsdp->length));
        if (!checksum_valid(full_rsdp.ptr(), rsdp->length))
            return Error::from_errno(EINVAL);

        if (rsdp->xsdt_ptr)
            return search_table_in_xsdt(PhysicalAddress(rsdp->xsdt_ptr), signature);
        return search_table_in_rsdt(PhysicalAddress(rsdp->base.rsdt_ptr), signature);
    }

    return Error::from_errno(EINVAL);
}

ErrorOr<Optional<PhysicalAddress>> search_table_in_rsdt(PhysicalAddress rsdt_address, StringView signature)
{
    VERIFY(signature.length() == 4);

    auto header = TRY(Memory::map_typed<Structures::SDTHeader>(rsdt_address));
    auto length = header->length;
    if (length < sizeof(Structures::SDTHeader) || length > MAX_ACPI_TABLE_LENGTH)
        return Error::from_errno(EINVAL);
    auto entries_length = length - sizeof(Structures::SDTHeader);
    if (entries_length % sizeof(u32) != 0)
        return Error::from_errno(EINVAL);

    auto rsdt = TRY(Memory::map_typed<Structures::RSDT>(rsdt_address, length));
    if (memcmp(rsdt->h.signature, "RSDT", 4) != 0 || !checksum_valid(reinterpret_cast<u8 const*>(rsdt.ptr()), length))
        return Error::from_errno(EINVAL);

    auto entries_count = entries_length / sizeof(u32);
    for (size_t i = 0; i < entries_count; ++i) {
        auto table_address = rsdt->table_ptrs[i];
        if (table_address && match_table_signature(PhysicalAddress((PhysicalPtr)table_address), signature))
            return PhysicalAddress((PhysicalPtr)table_address);
    }
    return Optional<PhysicalAddress> {};
}
}

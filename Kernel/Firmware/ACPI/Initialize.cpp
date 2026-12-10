/*
 * Copyright (c) 2020-2021, Liav A. <liavalb@hotmail.co.il>
 * Copyright (c) 2020, Andreas Kling <kling@serenityos.org>
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#include <Kernel/Boot/BootInfo.h>
#include <Kernel/Boot/CommandLine.h>
#include <Kernel/Firmware/ACPI/Parser.h>
#include <Kernel/Firmware/ACPI/StaticParsing.h>
#include <Kernel/Memory/TypedMapping.h>
#include <Kernel/Sections.h>

namespace Kernel::ACPI {

UNMAP_AFTER_INIT void initialize()
{
    auto feature_level = kernel_command_line().acpi_feature_level();
    if (feature_level == AcpiFeatureLevel::Disabled)
        return;

    auto rsdp = StaticParsing::find_rsdp();
    if (!rsdp.has_value())
        return;

    auto facp_or_error = StaticParsing::find_table(rsdp.value(), "FACP"sv);
    if (facp_or_error.is_error()) {
        dbgln("ACPI: Failed to locate a valid FADT");
        return;
    }
    auto facp = facp_or_error.release_value();
    if (!facp.has_value())
        return;

    auto facp_header_or_error = Memory::map_typed<Structures::SDTHeader>(facp.value());
    if (facp_header_or_error.is_error())
        return;
    auto facp_length = facp_header_or_error.value()->length;
    constexpr size_t minimum_fadt_length = __builtin_offsetof(Structures::FADT, flags) + sizeof(u32);
    if (facp_length < minimum_fadt_length || facp_length > (1u << 20)) {
        dbgln("ACPI: Invalid FADT length {}", facp_length);
        return;
    }

    auto facp_table_or_error = Memory::map_typed<Structures::FADT>(facp.value(), facp_length);
    if (facp_table_or_error.is_error())
        return;
    InterruptNumber irq_line = facp_table_or_error.value()->sci_int;

    Parser::must_initialize(rsdp.value(), facp.value(), irq_line);
    if (kernel_command_line().acpi_feature_level() == AcpiFeatureLevel::Enabled)
        Parser::the()->enable_aml_parsing();
}

bool is_enabled()
{
    return Parser::the() && !Parser::the()->main_system_description_table().is_null();
}

}

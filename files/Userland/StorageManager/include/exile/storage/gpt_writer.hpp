#pragma once

#include <exile/storage/storage_manager.hpp>

#include <array>
#include <cstdint>
#include <vector>

namespace exile::storage {

struct GptPartitionSpec {
    std::array<uint8_t, 16> type_guid {};
    std::array<uint8_t, 16> unique_guid {};
    uint64_t first_lba { 0 };
    uint64_t block_count { 0 };
};

struct GptIntegrityReport {
    bool primary_header_ok { false };
    bool primary_entries_ok { false };
    bool backup_header_ok { false };
    bool backup_entries_ok { false };
    bool disk_guids_match { false };
    bool entry_crcs_match { false };
    uint64_t first_usable_lba { 0 };
    uint64_t last_usable_lba { 0 };
    uint32_t partition_count { 0 };

    bool healthy() const noexcept
    {
        return primary_header_ok && primary_entries_ok
            && backup_header_ok && backup_entries_ok
            && disk_guids_match && entry_crcs_match;
    }
};

// Write a protective MBR, primary GPT header + entry table, and backup GPT
// entry table + header to the registered block device.
Error format_gpt(
    DeviceRegistry& registry,
    DeviceId device,
    std::array<uint8_t, 16> const& disk_guid,
    std::vector<GptPartitionSpec> const& partitions,
    uint32_t entry_count = 128);

// Verify both primary and backup GPT headers, CRCs, entry arrays, and bounds.
Error verify_gpt(
    DeviceRegistry& registry,
    DeviceId device,
    GptIntegrityReport& report);

// Recover a damaged primary GPT from a verified backup GPT, or a damaged
// backup GPT from a verified primary GPT. Fails if both copies are damaged.
Error repair_gpt(
    DeviceRegistry& registry,
    DeviceId device,
    GptIntegrityReport& before_repair);

} // namespace exile::storage

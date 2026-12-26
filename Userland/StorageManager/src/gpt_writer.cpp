#include <exile/storage/gpt_writer.hpp>

#include <algorithm>
#include <cstring>
#include <limits>

namespace exile::storage {
namespace {

constexpr uint32_t kGptHeaderSize = 92;
constexpr uint32_t kGptEntrySize = 128;
constexpr uint32_t kGptRevision = 0x00010000U;
constexpr uint32_t kMinEntries = 1;
constexpr uint32_t kMaxEntries = 16384;

void put_u32(uint8_t* p, uint32_t v) noexcept
{
    for (int i = 0; i < 4; ++i)
        p[i] = static_cast<uint8_t>((v >> (8 * i)) & 0xFFU);
}

void put_u64(uint8_t* p, uint64_t v) noexcept
{
    for (int i = 0; i < 8; ++i)
        p[i] = static_cast<uint8_t>((v >> (8 * i)) & 0xFFU);
}

uint32_t get_u32(uint8_t const* p) noexcept
{
    uint32_t v = 0;
    for (int i = 0; i < 4; ++i)
        v |= static_cast<uint32_t>(p[i]) << (8 * i);
    return v;
}

uint64_t get_u64(uint8_t const* p) noexcept
{
    uint64_t v = 0;
    for (int i = 0; i < 8; ++i)
        v |= static_cast<uint64_t>(p[i]) << (8 * i);
    return v;
}

bool is_zero_guid(uint8_t const* p) noexcept
{
    return std::all_of(p, p + 16, [](uint8_t b) { return b == 0; });
}

struct ParsedHeader {
    uint64_t current_lba { 0 };
    uint64_t backup_lba { 0 };
    uint64_t first_usable_lba { 0 };
    uint64_t last_usable_lba { 0 };
    std::array<uint8_t, 16> disk_guid {};
    uint64_t entries_lba { 0 };
    uint32_t entry_count { 0 };
    uint32_t entry_size { 0 };
    uint32_t entries_crc32 { 0 };
};

bool parse_and_check_header(
    std::vector<uint8_t> const& sector,
    uint64_t expected_lba,
    uint64_t block_count,
    uint32_t block_size,
    ParsedHeader& out) noexcept
{
    if (sector.size() < kGptHeaderSize || std::memcmp(sector.data(), "EFI PART", 8) != 0)
        return false;
    uint32_t header_size = get_u32(sector.data() + 12);
    if (header_size < kGptHeaderSize || header_size > block_size)
        return false;
    uint32_t recorded_crc = get_u32(sector.data() + 16);
    std::vector<uint8_t> copy(sector.begin(), sector.begin() + header_size);
    std::fill(copy.begin() + 16, copy.begin() + 20, uint8_t { 0 });
    if (PartitionManager::crc32(copy.data(), copy.size()) != recorded_crc)
        return false;

    out.current_lba = get_u64(sector.data() + 24);
    out.backup_lba = get_u64(sector.data() + 32);
    out.first_usable_lba = get_u64(sector.data() + 40);
    out.last_usable_lba = get_u64(sector.data() + 48);
    std::copy(sector.begin() + 56, sector.begin() + 72, out.disk_guid.begin());
    out.entries_lba = get_u64(sector.data() + 72);
    out.entry_count = get_u32(sector.data() + 80);
    out.entry_size = get_u32(sector.data() + 84);
    out.entries_crc32 = get_u32(sector.data() + 88);

    if (out.current_lba != expected_lba || out.backup_lba >= block_count)
        return false;
    if (out.first_usable_lba > out.last_usable_lba || out.last_usable_lba >= block_count)
        return false;
    if (out.entry_count < kMinEntries || out.entry_count > kMaxEntries)
        return false;
    if (out.entry_size < kGptEntrySize || out.entry_size > 4096 || (out.entry_size % 8) != 0)
        return false;
    uint64_t bytes = static_cast<uint64_t>(out.entry_count) * out.entry_size;
    if (bytes > 16ULL * 1024 * 1024 || out.entries_lba >= block_count)
        return false;
    uint64_t blocks = (bytes + block_size - 1) / block_size;
    return blocks <= block_count - out.entries_lba;
}

std::vector<uint8_t> build_header_sector(
    uint32_t block_size,
    uint64_t current_lba,
    uint64_t backup_lba,
    uint64_t first_usable_lba,
    uint64_t last_usable_lba,
    std::array<uint8_t, 16> const& disk_guid,
    uint64_t entries_lba,
    uint32_t entry_count,
    uint32_t entries_crc)
{
    std::vector<uint8_t> h(block_size, 0);
    std::memcpy(h.data(), "EFI PART", 8);
    put_u32(h.data() + 8, kGptRevision);
    put_u32(h.data() + 12, kGptHeaderSize);
    put_u64(h.data() + 24, current_lba);
    put_u64(h.data() + 32, backup_lba);
    put_u64(h.data() + 40, first_usable_lba);
    put_u64(h.data() + 48, last_usable_lba);
    std::copy(disk_guid.begin(), disk_guid.end(), h.begin() + 56);
    put_u64(h.data() + 72, entries_lba);
    put_u32(h.data() + 80, entry_count);
    put_u32(h.data() + 84, kGptEntrySize);
    put_u32(h.data() + 88, entries_crc);
    put_u32(h.data() + 16, PartitionManager::crc32(h.data(), kGptHeaderSize));
    return h;
}

bool read_and_check_entries(
    DeviceRegistry& registry,
    DeviceId device,
    uint32_t block_size,
    ParsedHeader const& header,
    std::vector<uint8_t>& table_out,
    uint32_t& live_count)
{
    uint64_t bytes = static_cast<uint64_t>(header.entry_count) * header.entry_size;
    uint64_t blocks = (bytes + block_size - 1) / block_size;
    if (blocks > std::numeric_limits<uint32_t>::max())
        return false;
    table_out.assign(static_cast<size_t>(blocks) * block_size, 0);
    if (registry.read(device, { header.entries_lba, static_cast<uint32_t>(blocks) }, table_out.data(), table_out.size()) != Error::ok)
        return false;
    if (PartitionManager::crc32(table_out.data(), static_cast<size_t>(bytes)) != header.entries_crc32)
        return false;

    std::vector<std::pair<uint64_t, uint64_t>> ranges;
    for (uint32_t i = 0; i < header.entry_count; ++i) {
        uint8_t const* entry = table_out.data() + static_cast<size_t>(i) * header.entry_size;
        if (is_zero_guid(entry))
            continue;
        uint64_t start = get_u64(entry + 32);
        uint64_t end = get_u64(entry + 40);
        if (start > end || start < header.first_usable_lba || end > header.last_usable_lba)
            return false;
        ranges.emplace_back(start, end);
    }
    std::sort(ranges.begin(), ranges.end());
    for (size_t i = 1; i < ranges.size(); ++i) {
        if (ranges[i].first <= ranges[i - 1].second)
            return false;
    }
    live_count = static_cast<uint32_t>(ranges.size());
    return true;
}

} // namespace

Error format_gpt(
    DeviceRegistry& registry,
    DeviceId device,
    std::array<uint8_t, 16> const& disk_guid,
    std::vector<GptPartitionSpec> const& partitions,
    uint32_t entry_count)
{
    DeviceSnapshot snap;
    auto err = registry.inspect(device, snap);
    if (err != Error::ok)
        return err;
    if (snap.info.read_only)
        return Error::read_only;
    if (snap.info.block_size < 512)
        return Error::unsupported;
    if (entry_count < kMinEntries || entry_count > kMaxEntries || partitions.size() > entry_count)
        return Error::invalid_argument;
    if (is_zero_guid(disk_guid.data()))
        return Error::invalid_argument;

    uint64_t table_bytes = static_cast<uint64_t>(entry_count) * kGptEntrySize;
    if (table_bytes > 16ULL * 1024 * 1024)
        return Error::invalid_argument;
    uint64_t table_blocks = (table_bytes + snap.info.block_size - 1) / snap.info.block_size;
    // MBR (1) + primary header (1) + primary entries + >=1 usable block + backup entries + backup header (1).
    uint64_t overhead = 3 + 2 * table_blocks;
    if (snap.info.block_count <= overhead)
        return Error::out_of_range;

    uint64_t first_usable = 2 + table_blocks;
    uint64_t last_usable = snap.info.block_count - 2 - table_blocks;
    uint64_t backup_header_lba = snap.info.block_count - 1;
    uint64_t backup_entries_lba = backup_header_lba - table_blocks;

    // Validate partition specs before writing anything to the device.
    std::vector<std::pair<uint64_t, uint64_t>> ranges;
    ranges.reserve(partitions.size());
    for (auto const& part : partitions) {
        if (is_zero_guid(part.type_guid.data()) || part.block_count == 0)
            return Error::invalid_argument;
        if (part.first_lba < first_usable || part.first_lba > last_usable)
            return Error::out_of_range;
        if (part.block_count - 1 > last_usable - part.first_lba)
            return Error::out_of_range;
        ranges.emplace_back(part.first_lba, part.first_lba + part.block_count - 1);
    }
    std::sort(ranges.begin(), ranges.end());
    for (size_t i = 1; i < ranges.size(); ++i) {
        if (ranges[i].first <= ranges[i - 1].second)
            return Error::overlap;
    }

    // Build protective MBR at LBA 0.
    std::vector<uint8_t> mbr(snap.info.block_size, 0);
    uint8_t* pte = mbr.data() + 446;
    pte[4] = 0xEE;
    put_u32(pte + 8, 1);
    uint64_t protected_blocks = snap.info.block_count - 1;
    put_u32(pte + 12, static_cast<uint32_t>(std::min<uint64_t>(protected_blocks, 0xFFFFFFFFULL)));
    mbr[510] = 0x55;
    mbr[511] = 0xAA;

    // Build partition entry table.
    std::vector<uint8_t> table(static_cast<size_t>(table_blocks) * snap.info.block_size, 0);
    for (size_t i = 0; i < partitions.size(); ++i) {
        uint8_t* entry = table.data() + i * kGptEntrySize;
        auto const& part = partitions[i];
        std::copy(part.type_guid.begin(), part.type_guid.end(), entry);
        std::copy(part.unique_guid.begin(), part.unique_guid.end(), entry + 16);
        put_u64(entry + 32, part.first_lba);
        put_u64(entry + 40, part.first_lba + part.block_count - 1);
    }
    uint32_t entries_crc = PartitionManager::crc32(table.data(), static_cast<size_t>(table_bytes));

    auto primary_header = build_header_sector(
        snap.info.block_size, 1, backup_header_lba, first_usable, last_usable,
        disk_guid, 2, entry_count, entries_crc);
    auto backup_header = build_header_sector(
        snap.info.block_size, backup_header_lba, 1, first_usable, last_usable,
        disk_guid, backup_entries_lba, entry_count, entries_crc);

    uint32_t tb = static_cast<uint32_t>(table_blocks);
    if ((err = registry.write(device, { 0, 1 }, mbr.data(), mbr.size())) != Error::ok)
        return err;
    if ((err = registry.write(device, { 2, tb }, table.data(), table.size())) != Error::ok)
        return err;
    if ((err = registry.write(device, { 1, 1 }, primary_header.data(), primary_header.size())) != Error::ok)
        return err;
    if ((err = registry.write(device, { backup_entries_lba, tb }, table.data(), table.size())) != Error::ok)
        return err;
    return registry.write(device, { backup_header_lba, 1 }, backup_header.data(), backup_header.size());
}

Error verify_gpt(DeviceRegistry& registry, DeviceId device, GptIntegrityReport& report)
{
    report = GptIntegrityReport {};
    DeviceSnapshot snap;
    auto err = registry.inspect(device, snap);
    if (err != Error::ok)
        return err;
    if (snap.info.block_size < 512 || snap.info.block_count < 6)
        return Error::malformed;

    std::vector<uint8_t> primary_sec(snap.info.block_size);
    std::vector<uint8_t> backup_sec(snap.info.block_size);
    if ((err = registry.read(device, { 1, 1 }, primary_sec.data(), primary_sec.size())) != Error::ok)
        return err;
    if ((err = registry.read(device, { snap.info.block_count - 1, 1 }, backup_sec.data(), backup_sec.size())) != Error::ok)
        return err;

    ParsedHeader primary {};
    ParsedHeader backup {};
    report.primary_header_ok = parse_and_check_header(primary_sec, 1, snap.info.block_count, snap.info.block_size, primary);
    report.backup_header_ok = parse_and_check_header(backup_sec, snap.info.block_count - 1, snap.info.block_count, snap.info.block_size, backup);

    std::vector<uint8_t> table;
    uint32_t primary_live = 0;
    uint32_t backup_live = 0;
    if (report.primary_header_ok) {
        report.primary_entries_ok = read_and_check_entries(registry, device, snap.info.block_size, primary, table, primary_live);
        report.first_usable_lba = primary.first_usable_lba;
        report.last_usable_lba = primary.last_usable_lba;
        report.partition_count = primary_live;
    }
    if (report.backup_header_ok) {
        report.backup_entries_ok = read_and_check_entries(registry, device, snap.info.block_size, backup, table, backup_live);
        if (!report.primary_header_ok) {
            report.first_usable_lba = backup.first_usable_lba;
            report.last_usable_lba = backup.last_usable_lba;
            report.partition_count = backup_live;
        }
    }
    if (report.primary_header_ok && report.backup_header_ok) {
        report.disk_guids_match = (primary.disk_guid == backup.disk_guid);
        report.entry_crcs_match = (primary.entries_crc32 == backup.entries_crc32);
    }
    return Error::ok;
}

Error repair_gpt(DeviceRegistry& registry, DeviceId device, GptIntegrityReport& before_repair)
{
    auto err = verify_gpt(registry, device, before_repair);
    if (err != Error::ok)
        return err;
    if (before_repair.healthy())
        return Error::ok;

    DeviceSnapshot snap;
    if ((err = registry.inspect(device, snap)) != Error::ok)
        return err;
    if (snap.info.read_only)
        return Error::read_only;

    bool primary_good = before_repair.primary_header_ok && before_repair.primary_entries_ok;
    bool backup_good = before_repair.backup_header_ok && before_repair.backup_entries_ok;
    if (!primary_good && !backup_good)
        return Error::checksum;

    uint64_t source_lba = primary_good ? 1 : (snap.info.block_count - 1);
    std::vector<uint8_t> source_sec(snap.info.block_size);
    if ((err = registry.read(device, { source_lba, 1 }, source_sec.data(), source_sec.size())) != Error::ok)
        return err;

    ParsedHeader src {};
    if (!parse_and_check_header(source_sec, source_lba, snap.info.block_count, snap.info.block_size, src))
        return Error::checksum;

    std::vector<uint8_t> table;
    uint32_t live = 0;
    if (!read_and_check_entries(registry, device, snap.info.block_size, src, table, live))
        return Error::checksum;

    uint64_t table_bytes = static_cast<uint64_t>(src.entry_count) * src.entry_size;
    uint64_t table_blocks = (table_bytes + snap.info.block_size - 1) / snap.info.block_size;
    uint64_t backup_header_lba = snap.info.block_count - 1;
    uint64_t target_header_lba = primary_good ? backup_header_lba : 1;
    uint64_t target_entries_lba = primary_good ? (backup_header_lba - table_blocks) : 2;

    auto rebuilt = build_header_sector(
        snap.info.block_size,
        target_header_lba,
        source_lba,
        src.first_usable_lba,
        src.last_usable_lba,
        src.disk_guid,
        target_entries_lba,
        src.entry_count,
        src.entries_crc32);

    if ((err = registry.write(device, { target_entries_lba, static_cast<uint32_t>(table_blocks) }, table.data(), table.size())) != Error::ok)
        return err;
    return registry.write(device, { target_header_lba, 1 }, rebuilt.data(), rebuilt.size());
}

} // namespace exile::storage

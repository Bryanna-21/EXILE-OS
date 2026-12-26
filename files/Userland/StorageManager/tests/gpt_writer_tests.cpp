#include <exile/storage/gpt_writer.hpp>

#include <cassert>
#include <cstring>
#include <iostream>
#include <memory>
#include <vector>

using namespace exile::storage;

namespace {

class MemoryBlockDevice final : public BlockDevice {
public:
    MemoryBlockDevice(uint32_t block_size, uint64_t block_count, bool read_only = false, std::string name = "memdisk")
        : info_ { std::move(name), block_size, block_count, read_only, false }
        , data_(static_cast<size_t>(block_size) * static_cast<size_t>(block_count), 0)
    {
    }

    DeviceInfo info() const override { return info_; }

    Error read(Request req, uint8_t* out, size_t len) override
    {
        size_t offset = static_cast<size_t>(req.lba) * info_.block_size;
        size_t bytes = static_cast<size_t>(req.blocks) * info_.block_size;
        if (offset + bytes > data_.size() || len < bytes)
            return Error::out_of_range;
        std::memcpy(out, data_.data() + offset, bytes);
        return Error::ok;
    }

    Error write(Request req, uint8_t const* in, size_t len) override
    {
        if (info_.read_only)
            return Error::read_only;
        size_t offset = static_cast<size_t>(req.lba) * info_.block_size;
        size_t bytes = static_cast<size_t>(req.blocks) * info_.block_size;
        if (offset + bytes > data_.size() || len < bytes)
            return Error::out_of_range;
        std::memcpy(data_.data() + offset, in, bytes);
        return Error::ok;
    }

    void corrupt_byte(uint64_t lba, size_t offset)
    {
        data_[static_cast<size_t>(lba) * info_.block_size + offset] ^= 0xFFU;
    }

private:
    DeviceInfo info_;
    std::vector<uint8_t> data_;
};

std::array<uint8_t, 16> make_guid(uint8_t tag)
{
    std::array<uint8_t, 16> g {};
    g.fill(tag);
    return g;
}

void test_format_scan_and_verify()
{
    DeviceRegistry reg;
    auto dev = std::make_shared<MemoryBlockDevice>(512, 2048);
    DeviceId id {};
    assert(reg.register_device(dev, id) == Error::ok);

    std::vector<GptPartitionSpec> specs = {
        { make_guid(0x11), make_guid(0xA1), 64, 512 },
        { make_guid(0x22), make_guid(0xB2), 576, 1024 },
    };

    assert(format_gpt(reg, id, make_guid(0x99), specs) == Error::ok);

    PartitionManager pm(reg);
    PartitionScan scan;
    assert(pm.scan(id, scan) == Error::ok);
    assert(scan.table == PartitionTable::gpt);
    assert(scan.partitions.size() == 2);
    assert(scan.partitions[0].first_lba == 64);
    assert(scan.partitions[0].block_count == 512);
    assert(scan.partitions[1].first_lba == 576);
    assert(scan.partitions[1].block_count == 1024);

    GptIntegrityReport report;
    assert(verify_gpt(reg, id, report) == Error::ok);
    assert(report.healthy());
    assert(report.partition_count == 2);
}

void test_rejects_overlap_and_readonly()
{
    DeviceRegistry reg;
    auto rw = std::make_shared<MemoryBlockDevice>(512, 2048, false, "memdisk-rw");
    auto ro = std::make_shared<MemoryBlockDevice>(512, 2048, true, "memdisk-ro");
    DeviceId rw_id {}, ro_id {};
    assert(reg.register_device(rw, rw_id) == Error::ok);
    assert(reg.register_device(ro, ro_id) == Error::ok);

    std::vector<GptPartitionSpec> overlapping = {
        { make_guid(0x11), make_guid(0xA1), 100, 200 },
        { make_guid(0x22), make_guid(0xB2), 250, 200 },
    };
    assert(format_gpt(reg, rw_id, make_guid(0x42), overlapping) == Error::overlap);
    assert(format_gpt(reg, ro_id, make_guid(0x42), {}) == Error::read_only);
    assert(format_gpt(reg, rw_id, make_guid(0x00), {}) == Error::invalid_argument);
}

void test_repair_primary_and_backup()
{
    DeviceRegistry reg;
    auto dev = std::make_shared<MemoryBlockDevice>(512, 2048);
    DeviceId id {};
    assert(reg.register_device(dev, id) == Error::ok);

    std::vector<GptPartitionSpec> specs = {
        { make_guid(0x33), make_guid(0xC3), 128, 256 },
    };
    assert(format_gpt(reg, id, make_guid(0x77), specs) == Error::ok);

    // Corrupt primary header and recover from backup.
    dev->corrupt_byte(1, 30);
    GptIntegrityReport before {};
    assert(repair_gpt(reg, id, before) == Error::ok);
    assert(!before.primary_header_ok);
    assert(before.backup_header_ok);
    GptIntegrityReport after {};
    assert(verify_gpt(reg, id, after) == Error::ok);
    assert(after.healthy());

    // Corrupt backup entry table and recover from primary.
    dev->corrupt_byte(2047 - 32, 0);
    assert(repair_gpt(reg, id, before) == Error::ok);
    assert(before.primary_header_ok);
    assert(!before.backup_entries_ok);
    assert(verify_gpt(reg, id, after) == Error::ok);
    assert(after.healthy());

    // Corrupt both headers: repair must refuse cleanly.
    dev->corrupt_byte(1, 0);
    dev->corrupt_byte(2047, 0);
    assert(repair_gpt(reg, id, before) == Error::checksum);
}

} // namespace

int main()
{
    test_format_scan_and_verify();
    test_rejects_overlap_and_readonly();
    test_repair_primary_and_backup();
    std::cout << "All GPT writer tests passed.\n";
    return 0;
}

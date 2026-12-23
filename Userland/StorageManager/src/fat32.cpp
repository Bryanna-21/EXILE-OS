#include <exile/storage/fat32.hpp>

#include <algorithm>
#include <array>
#include <cctype>
#include <cstring>
#include <limits>
#include <new>
#include <string>
#include <utility>
#include <vector>

namespace exile::storage::fat32 {
namespace {

constexpr std::uint32_t eoc_min = 0x0ffffff8u;
constexpr std::uint32_t bad_cluster = 0x0ffffff7u;
constexpr std::uint32_t reserved_min = 0x0ffffff0u;
constexpr std::uint32_t max_cluster_count = 0x0fffffedu;

std::uint16_t le16(std::uint8_t const* p)
{
    return static_cast<std::uint16_t>(p[0] | (std::uint16_t(p[1]) << 8));
}
std::uint32_t le32(std::uint8_t const* p)
{
    return std::uint32_t(p[0]) | (std::uint32_t(p[1]) << 8)
        | (std::uint32_t(p[2]) << 16) | (std::uint32_t(p[3]) << 24);
}
bool power_of_two(std::uint32_t n)
{
    return n && !(n & (n - 1));
}

struct Volume {
    DeviceRegistry& devices;
    DeviceId device;
    Partition partition;
    std::uint32_t sector_size {};
    std::uint32_t sectors_per_cluster {};
    std::uint32_t cluster_bytes {};
    std::uint32_t reserved_sectors {};
    std::uint32_t fat_count {};
    std::uint32_t fat_sectors {};
    std::uint32_t total_sectors {};
    std::uint32_t first_data_sector {};
    std::uint32_t cluster_count {};
    std::uint32_t root_cluster {};

    Error read_sectors(std::uint32_t sector, std::uint32_t count, std::uint8_t* out)
    {
        if (!count || sector >= total_sectors || count > total_sectors - sector)
            return Error::out_of_range;
        if (partition.first_lba > UINT64_MAX - sector)
            return Error::overflow;
        auto const bytes = std::uint64_t(count) * sector_size;
        if (bytes > SIZE_MAX)
            return Error::overflow;
        return devices.read(device, { partition.first_lba + sector, count },
            out, static_cast<std::size_t>(bytes));
    }

    Error read_bytes(std::uint64_t offset, std::size_t length, std::uint8_t* out)
    {
        if (length && !out)
            return Error::invalid_argument;
        std::uint64_t const volume_bytes = std::uint64_t(total_sectors) * sector_size;
        if (offset > volume_bytes || length > volume_bytes - offset)
            return Error::out_of_range;
        if (!length)
            return Error::ok;
        auto const first = offset / sector_size;
        auto const last = (offset + length - 1) / sector_size;
        auto const count64 = last - first + 1;
        if (count64 > UINT32_MAX || count64 > SIZE_MAX / sector_size)
            return Error::overflow;
        std::vector<std::uint8_t> scratch;
        try {
            scratch.resize(static_cast<std::size_t>(count64) * sector_size);
        } catch (...) {
            return Error::unavailable;
        }
        auto error = read_sectors(static_cast<std::uint32_t>(first),
            static_cast<std::uint32_t>(count64), scratch.data());
        if (error != Error::ok)
            return error;
        auto const within = static_cast<std::size_t>(offset % sector_size);
        std::memcpy(out, scratch.data() + within, length);
        return Error::ok;
    }

    bool valid_cluster(std::uint32_t c) const
    {
        return c >= 2 && c < cluster_count + 2;
    }

    Error next_cluster(std::uint32_t cluster, std::uint32_t& next)
    {
        if (!valid_cluster(cluster))
            return Error::malformed;
        std::uint8_t raw[4] {};
        std::uint64_t const fat_offset = std::uint64_t(reserved_sectors) * sector_size
            + std::uint64_t(cluster) * 4;
        auto error = read_bytes(fat_offset, sizeof(raw), raw);
        if (error != Error::ok)
            return error;
        next = le32(raw) & 0x0fffffffu;
        if (next >= eoc_min)
            return Error::ok;
        if (next == bad_cluster || next < 2 || next >= reserved_min || !valid_cluster(next))
            return Error::malformed;
        return Error::ok;
    }

    Error read_cluster(std::uint32_t cluster, std::vector<std::uint8_t>& out)
    {
        if (!valid_cluster(cluster))
            return Error::malformed;
        std::uint64_t const sector = std::uint64_t(first_data_sector)
            + std::uint64_t(cluster - 2) * sectors_per_cluster;
        if (sector > UINT32_MAX || sector + sectors_per_cluster > total_sectors)
            return Error::out_of_range;
        try {
            out.resize(cluster_bytes);
        } catch (...) {
            return Error::unavailable;
        }
        return read_sectors(static_cast<std::uint32_t>(sector), sectors_per_cluster, out.data());
    }
};

class ClusterCycleDetector {
public:
    ClusterCycleDetector(Volume& volume, std::uint32_t first)
        : volume_(volume)
        , slow_(first)
        , fast_(first)
    {
    }

    Error advance()
    {
        if (finished_)
            return Error::ok;
        std::uint32_t next = 0;
        auto error = volume_.next_cluster(slow_, next);
        if (error != Error::ok)
            return error;
        if (next >= eoc_min) {
            finished_ = true;
            return Error::ok;
        }
        slow_ = next;

        error = volume_.next_cluster(fast_, next);
        if (error != Error::ok)
            return error;
        if (next >= eoc_min) {
            finished_ = true;
            return Error::ok;
        }
        fast_ = next;
        error = volume_.next_cluster(fast_, next);
        if (error != Error::ok)
            return error;
        if (next >= eoc_min) {
            finished_ = true;
            return Error::ok;
        }
        fast_ = next;
        return slow_ == fast_ ? Error::malformed : Error::ok;
    }

private:
    Volume& volume_;
    std::uint32_t slow_;
    std::uint32_t fast_;
    bool finished_ {};
};

Error make_volume(DeviceRegistry& devices, DeviceId id, Partition const& partition,
    std::shared_ptr<Volume>& result)
{
    DeviceSnapshot snapshot;
    auto error = devices.inspect(id, snapshot);
    if (error != Error::ok)
        return error;
    if (!(partition.device == id) || partition.block_count == 0)
        return Error::invalid_argument;
    if (partition.first_lba >= snapshot.info.block_count
        || partition.block_count > snapshot.info.block_count - partition.first_lba)
        return Error::out_of_range;
    std::shared_ptr<Volume> volume;
    try {
        volume = std::make_shared<Volume>(Volume { devices, id, partition });
    } catch (...) {
        return Error::unavailable;
    }
    volume->sector_size = snapshot.info.block_size;
    if (volume->sector_size < 512 || volume->sector_size > 4096
        || !power_of_two(volume->sector_size))
        return Error::unsupported;

    std::vector<std::uint8_t> boot;
    try {
        boot.resize(volume->sector_size);
    } catch (...) {
        return Error::unavailable;
    }
    error = devices.read(id, { partition.first_lba, 1 }, boot.data(), boot.size());
    if (error != Error::ok)
        return error;
    if (boot[510] != 0x55 || boot[511] != 0xaa)
        return Error::malformed;

    auto const bytes_per_sector = le16(boot.data() + 11);
    auto const sectors_per_cluster = boot[13];
    auto const reserved = le16(boot.data() + 14);
    auto const fats = boot[16];
    auto const root_entries = le16(boot.data() + 17);
    auto const total16 = le16(boot.data() + 19);
    auto const fat16 = le16(boot.data() + 22);
    auto const ext_flags = le16(boot.data() + 40);
    auto const total32 = le32(boot.data() + 32);
    auto const fat32 = le32(boot.data() + 36);
    auto const fs_version = le16(boot.data() + 42);
    auto const root_cluster = le32(boot.data() + 44) & 0x0fffffffu;
    auto const ext_signature = boot[66];

    if (bytes_per_sector != volume->sector_size || !power_of_two(sectors_per_cluster)
        || sectors_per_cluster > 128 || reserved == 0 || (fats != 1 && fats != 2)
        || root_entries != 0 || total16 != 0 || fat16 != 0 || fat32 == 0
        || ext_flags != 0 || fs_version != 0
        || (ext_signature != 0x28 && ext_signature != 0x29))
        return Error::unsupported;

    std::uint32_t const total = total32;
    if (!total || total > partition.block_count)
        return Error::out_of_range;
    std::uint64_t const metadata_sectors = std::uint64_t(reserved)
        + std::uint64_t(fats) * fat32;
    if (metadata_sectors >= total || metadata_sectors > UINT32_MAX)
        return Error::malformed;
    auto const data_sectors = std::uint64_t(total) - metadata_sectors;
    auto const clusters64 = data_sectors / sectors_per_cluster;
    if (clusters64 < 65525 || clusters64 > max_cluster_count)
        return Error::unsupported;
    auto const fat_entries = (std::uint64_t(fat32) * bytes_per_sector) / 4;
    if (fat_entries < clusters64 + 2 || !root_cluster
        || root_cluster < 2 || root_cluster >= clusters64 + 2)
        return Error::malformed;
    if (std::uint64_t(sectors_per_cluster) * bytes_per_sector > SIZE_MAX)
        return Error::overflow;

    volume->sectors_per_cluster = sectors_per_cluster;
    volume->cluster_bytes = std::uint32_t(sectors_per_cluster) * bytes_per_sector;
    volume->reserved_sectors = reserved;
    volume->fat_count = fats;
    volume->fat_sectors = fat32;
    volume->total_sectors = total;
    volume->first_data_sector = static_cast<std::uint32_t>(metadata_sectors);
    volume->cluster_count = static_cast<std::uint32_t>(clusters64);
    volume->root_cluster = root_cluster;

    std::uint8_t fat_header[8] {};
    error = volume->read_bytes(std::uint64_t(reserved) * bytes_per_sector,
        sizeof(fat_header), fat_header);
    if (error != Error::ok)
        return error;
    auto const fat0 = le32(fat_header) & 0x0fffffffu;
    auto const fat1 = le32(fat_header + 4) & 0x0fffffffu;
    if ((fat0 & 0x0fffff00u) != 0x0fffff00u || (fat0 & 0xffu) != boot[21]
        || fat1 < eoc_min)
        return Error::malformed;
    result = std::move(volume);
    return Error::ok;
}

struct Entry {
    std::string name;
    std::uint8_t attributes {};
    std::uint32_t cluster {};
    std::uint32_t size {};
};

std::string short_name(std::uint8_t const* entry)
{
    std::string base(reinterpret_cast<char const*>(entry), 8);
    std::string ext(reinterpret_cast<char const*>(entry + 8), 3);
    while (!base.empty() && base.back() == ' ')
        base.pop_back();
    while (!ext.empty() && ext.back() == ' ')
        ext.pop_back();
    for (auto& c : base) {
        if (c == static_cast<char>(0x05))
            c = static_cast<char>(0xe5);
        else
            c = static_cast<char>(std::toupper(static_cast<unsigned char>(c)));
    }
    for (auto& c : ext)
        c = static_cast<char>(std::toupper(static_cast<unsigned char>(c)));
    return ext.empty() ? base : base + "." + ext;
}

std::uint8_t lfn_checksum(std::uint8_t const* name)
{
    std::uint8_t sum = 0;
    for (unsigned i = 0; i < 11; ++i)
        sum = static_cast<std::uint8_t>(((sum & 1) ? 0x80 : 0) + (sum >> 1) + name[i]);
    return sum;
}

void append_utf8(std::string& out, std::uint16_t c)
{
    if (c == 0 || c == 0xffff)
        return;
    if (c < 0x80)
        out.push_back(static_cast<char>(c));
    else if (c < 0x800) {
        out.push_back(static_cast<char>(0xc0 | (c >> 6)));
        out.push_back(static_cast<char>(0x80 | (c & 0x3f)));
    } else {
        out.push_back(static_cast<char>(0xe0 | (c >> 12)));
        out.push_back(static_cast<char>(0x80 | ((c >> 6) & 0x3f)));
        out.push_back(static_cast<char>(0x80 | (c & 0x3f)));
    }
}

class Filesystem final : public VfsFilesystemInstance
    , public exile::vfs::Filesystem {
public:
    explicit Filesystem(std::shared_ptr<Volume> volume)
        : volume_(std::move(volume))
    {
    }

    std::string_view type() const noexcept override
    {
        return "fat32";
    }
    std::shared_ptr<exile::vfs::Filesystem> vfs_filesystem() const noexcept override
    {
        return self_.lock();
    }
    bool supports(exile::vfs::NodeType type) const noexcept override
    {
        return type == exile::vfs::NodeType::regular || type == exile::vfs::NodeType::directory;
    }
    exile::vfs::FilesystemCapabilities capabilities() const noexcept override
    {
        exile::vfs::FilesystemCapabilities c;
        c.read = true;
        c.write = c.create = c.remove = c.rename = c.truncate = false;
        c.enumerate = true;
        c.symlinks = false;
        c.persistent = true;
        c.block_backed = true;
        return c;
    }

    exile::vfs::Error create(std::string_view, exile::vfs::NodeType, std::uint32_t,
        exile::vfs::Credentials const&) override
    {
        return exile::vfs::Error::read_only;
    }
    exile::vfs::Error remove(std::string_view, bool, exile::vfs::Credentials const&) override
    {
        return exile::vfs::Error::read_only;
    }
    exile::vfs::Error write(std::string_view, std::uint64_t, void const*, std::size_t,
        std::size_t& done, exile::vfs::Credentials const&) override
    {
        done = 0;
        return exile::vfs::Error::read_only;
    }
    exile::vfs::Error truncate(std::string_view, std::uint64_t,
        exile::vfs::Credentials const&) override
    {
        return exile::vfs::Error::read_only;
    }
    exile::vfs::Error rename(std::string_view, std::string_view,
        exile::vfs::Credentials const&) override
    {
        return exile::vfs::Error::read_only;
    }

    exile::vfs::Error stat(std::string_view path, exile::vfs::Metadata& metadata,
        exile::vfs::Credentials const&) override
    {
        Entry entry;
        bool root = false;
        auto error = resolve(path, entry, root);
        if (error != exile::vfs::Error::ok)
            return error;
        metadata = {};
        metadata.type = root || (entry.attributes & 0x10)
            ? exile::vfs::NodeType::directory
            : exile::vfs::NodeType::regular;
        metadata.size = metadata.type == exile::vfs::NodeType::directory ? 0 : entry.size;
        metadata.mode = metadata.type == exile::vfs::NodeType::directory ? 0555 : 0444;
        metadata.inode = root ? volume_->root_cluster : entry.cluster;
        return exile::vfs::Error::ok;
    }

    exile::vfs::Error check_access(std::string_view path, exile::vfs::Access access,
        exile::vfs::Credentials const&) override
    {
        Entry entry;
        bool root = false;
        auto error = resolve(path, entry, root);
        if (error != exile::vfs::Error::ok)
            return error;
        if (access == exile::vfs::Access::write_only || access == exile::vfs::Access::read_write)
            return exile::vfs::Error::read_only;
        if (access == exile::vfs::Access::execute
            && !(root || (entry.attributes & 0x10)))
            return exile::vfs::Error::permission_denied;
        return exile::vfs::Error::ok;
    }

    exile::vfs::Error read(std::string_view path, std::uint64_t offset, void* output,
        std::size_t length, std::size_t& done, exile::vfs::Credentials const&) override
    {
        done = 0;
        if (length && !output)
            return exile::vfs::Error::invalid_argument;
        Entry entry;
        bool root = false;
        auto error = resolve(path, entry, root);
        if (error != exile::vfs::Error::ok)
            return error;
        if (root || (entry.attributes & 0x10))
            return exile::vfs::Error::is_directory;
        if (offset >= entry.size || length == 0)
            return exile::vfs::Error::ok;
        auto const remaining = std::min<std::uint64_t>(length, entry.size - offset);
        auto* out = static_cast<std::uint8_t*>(output);
        auto const cluster_index = offset / volume_->cluster_bytes;
        if (cluster_index >= volume_->cluster_count)
            return exile::vfs::Error::io;
        auto within = static_cast<std::size_t>(offset % volume_->cluster_bytes);
        std::uint32_t cluster = entry.cluster;
        if (!cluster && entry.size)
            return exile::vfs::Error::io;
        ClusterCycleDetector cycle(*volume_, cluster);
        auto advance_cluster = [&]() -> exile::vfs::Error {
            std::uint32_t next = 0;
            auto io_error = volume_->next_cluster(cluster, next);
            if (io_error != Error::ok || next >= eoc_min)
                return exile::vfs::Error::io;
            cluster = next;
            return cycle.advance() == Error::ok
                ? exile::vfs::Error::ok
                : exile::vfs::Error::io;
        };
        for (std::uint64_t index = 0; index < cluster_index; ++index) {
            auto step_error = advance_cluster();
            if (step_error != exile::vfs::Error::ok)
                return step_error;
        }
        std::uint64_t left = remaining;
        while (left) {
            std::vector<std::uint8_t> data;
            auto io_error = volume_->read_cluster(cluster, data);
            if (io_error != Error::ok)
                return exile::vfs::Error::io;
            auto const amount = static_cast<std::size_t>(
                std::min<std::uint64_t>(left, data.size() - within));
            std::memcpy(out + done, data.data() + within, amount);
            done += amount;
            left -= amount;
            within = 0;
            if (!left)
                break;
            auto step_error = advance_cluster();
            if (step_error != exile::vfs::Error::ok)
                return step_error;
        }
        return exile::vfs::Error::ok;
    }

    exile::vfs::Error enumerate(std::string_view path, std::vector<exile::vfs::DirEntry>& out,
        exile::vfs::Credentials const&) override
    {
        Entry entry;
        bool root = false;
        auto error = resolve(path, entry, root);
        if (error != exile::vfs::Error::ok)
            return error;
        if (!(root || (entry.attributes & 0x10)))
            return exile::vfs::Error::not_directory;
        std::vector<Entry> entries;
        error = directory(root ? volume_->root_cluster : entry.cluster, entries);
        if (error != exile::vfs::Error::ok)
            return error;
        out.clear();
        try {
            out.reserve(entries.size());
            for (auto const& child : entries) {
                exile::vfs::Metadata metadata;
                metadata.type = (child.attributes & 0x10)
                    ? exile::vfs::NodeType::directory
                    : exile::vfs::NodeType::regular;
                metadata.size = metadata.type == exile::vfs::NodeType::directory ? 0 : child.size;
                metadata.mode = metadata.type == exile::vfs::NodeType::directory ? 0555 : 0444;
                metadata.inode = child.cluster;
                out.push_back({ child.name, metadata });
            }
        } catch (...) {
            out.clear();
            return exile::vfs::Error::no_space;
        }
        return exile::vfs::Error::ok;
    }

public:
    void set_self(std::shared_ptr<Filesystem> self)
    {
        self_ = std::move(self);
    }

private:
    std::shared_ptr<Volume> volume_;
    std::weak_ptr<Filesystem> self_;

    exile::vfs::Error directory(std::uint32_t first, std::vector<Entry>& out)
    {
        out.clear();
        if (!volume_->valid_cluster(first))
            return exile::vfs::Error::io;
        ClusterCycleDetector cycle(*volume_, first);
        std::uint32_t cluster = first;
        std::vector<std::uint16_t> long_name;
        std::uint8_t long_checksum = 0;
        bool long_active = false;
        std::size_t const offsets[] = { 1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30 };
        for (std::uint32_t hops = 0; hops < volume_->cluster_count; ++hops) {
            std::vector<std::uint8_t> data;
            auto error = volume_->read_cluster(cluster, data);
            if (error != Error::ok)
                return exile::vfs::Error::io;
            for (std::size_t pos = 0; pos + 32 <= data.size(); pos += 32) {
                auto const* raw = data.data() + pos;
                if (raw[0] == 0)
                    return exile::vfs::Error::ok;
                if (raw[0] == 0xe5) {
                    long_active = false;
                    long_name.clear();
                    continue;
                }
                if (raw[11] == 0x0f) {
                    auto const order = raw[0] & 0x1f;
                    if (raw[0] & 0x40) {
                        if (!order || order > 20) {
                            long_active = false;
                            long_name.clear();
                            continue;
                        }
                        long_name.assign(std::size_t(order) * 13, 0xffff);
                        long_checksum = raw[13];
                        long_active = true;
                    }
                    if (!long_active || !order || order > 20 || raw[13] != long_checksum) {
                        long_active = false;
                        long_name.clear();
                        continue;
                    }
                    auto const base = std::size_t(order - 1) * 13;
                    for (std::size_t i = 0; i < 13; ++i)
                        long_name[base + i] = le16(raw + offsets[i]);
                    continue;
                }
                if (raw[11] & 0x08) {
                    long_active = false;
                    long_name.clear();
                    continue;
                }
                Entry child;
                child.attributes = raw[11];
                child.cluster = (std::uint32_t(le16(raw + 20)) << 16)
                    | le16(raw + 26);
                child.cluster &= 0x0fffffffu;
                child.size = le32(raw + 28);
                child.name = short_name(raw);
                if (long_active && raw[13] == long_checksum
                    && lfn_checksum(raw) == long_checksum) {
                    std::string decoded;
                    for (auto code : long_name) {
                        if (code == 0 || code == 0xffff)
                            break;
                        append_utf8(decoded, code);
                    }
                    if (!decoded.empty())
                        child.name = std::move(decoded);
                }
                long_active = false;
                long_name.clear();
                if (child.name == "." || child.name == "..")
                    continue;
                if ((child.attributes & 0x10) && !volume_->valid_cluster(child.cluster))
                    return exile::vfs::Error::io;
                if (!(child.attributes & 0x10) && child.size && !volume_->valid_cluster(child.cluster))
                    return exile::vfs::Error::io;
                try {
                    out.push_back(std::move(child));
                } catch (...) {
                    return exile::vfs::Error::no_space;
                }
            }
            std::uint32_t next = 0;
            error = volume_->next_cluster(cluster, next);
            if (error != Error::ok)
                return exile::vfs::Error::io;
            if (next >= eoc_min)
                return exile::vfs::Error::ok;
            if (cycle.advance() != Error::ok)
                return exile::vfs::Error::io;
            cluster = next;
        }
        return exile::vfs::Error::io;
    }

    exile::vfs::Error resolve(std::string_view path, Entry& result, bool& root)
    {
        root = false;
        if (path.empty() || path.front() != '/')
            return exile::vfs::Error::invalid_path;
        std::uint32_t current = volume_->root_cluster;
        std::size_t pos = 1;
        if (path.size() == 1) {
            root = true;
            result = {};
            result.cluster = current;
            result.attributes = 0x10;
            return exile::vfs::Error::ok;
        }
        while (pos < path.size()) {
            auto end = path.find('/', pos);
            if (end == std::string_view::npos)
                end = path.size();
            auto component = path.substr(pos, end - pos);
            if (component.empty() || component == "." || component == "..")
                return exile::vfs::Error::invalid_path;
            std::vector<Entry> entries;
            auto error = directory(current, entries);
            if (error != exile::vfs::Error::ok)
                return error;
            auto found = std::find_if(entries.begin(), entries.end(), [&](Entry const& e) {
                if (e.name.size() != component.size())
                    return false;
                for (std::size_t i = 0; i < component.size(); ++i) {
                    if (std::toupper(static_cast<unsigned char>(e.name[i]))
                        != std::toupper(static_cast<unsigned char>(component[i])))
                        return false;
                }
                return true;
            });
            if (found == entries.end())
                return exile::vfs::Error::not_found;
            result = *found;
            if (end < path.size()) {
                if (!(result.attributes & 0x10))
                    return exile::vfs::Error::not_directory;
                current = result.cluster;
            }
            pos = end + 1;
            if (end == path.size())
                break;
        }
        return exile::vfs::Error::ok;
    }
};

} // namespace

int Driver::probe(DeviceId id, Partition const& partition, DeviceRegistry& devices)
{
    std::shared_ptr<Volume> volume;
    auto const error = make_volume(devices, id, partition, volume);
    if (error == Error::ok)
        return 90;
    if (error == Error::io || error == Error::unavailable)
        return 0;
    return 0;
}

Error Driver::mount(DeviceId id, Partition const& partition, DeviceRegistry& devices,
    std::shared_ptr<FilesystemInstance>& out)
{
    out.reset();
    std::shared_ptr<Volume> volume;
    auto error = make_volume(devices, id, partition, volume);
    if (error != Error::ok)
        return error;
    try {
        auto fs = std::make_shared<Filesystem>(std::move(volume));
        fs->set_self(fs);
        out = std::move(fs);
    } catch (std::bad_alloc const&) {
        return Error::unavailable;
    } catch (...) {
        return Error::io;
    }
    return Error::ok;
}

} // namespace exile::storage::fat32

#pragma once
#include <array>
#include <cstddef>
#include <cstdint>
#include <map>
#include <memory>
#include <mutex>
#include <string>
#include <string_view>
#include <vector>
namespace exile::vfs { class Filesystem; }
namespace exile::storage {
enum class Error { ok,
    invalid_argument,
    invalid_device,
    duplicate,
    not_found,
    unavailable,
    read_only,
    out_of_range,
    overflow,
    buffer_size,
    io,
    malformed,
    checksum,
    overlap,
    unsupported,
    busy,
    already_mounted,
    not_mounted,
    probe_failed };
char const* error_name(Error) noexcept;
struct DeviceInfo {
    std::string name;
    uint32_t block_size {};
    uint64_t block_count {};
    bool read_only {}, removable {};
};
struct Request {
    uint64_t lba {};
    uint32_t blocks {};
};
class BlockDevice {
public:
    virtual ~BlockDevice() = default;
    virtual DeviceInfo info() const = 0;
    virtual Error read(Request, uint8_t*, size_t) = 0;
    virtual Error write(Request, uint8_t const*, size_t) = 0;
};
struct DeviceId {
    uint32_t slot {}, generation {};
    friend bool operator==(DeviceId a, DeviceId b) { return a.slot == b.slot && a.generation == b.generation; }
};
struct DeviceSnapshot {
    DeviceId id;
    DeviceInfo info;
    bool online {};
    size_t active {};
};
class DeviceRegistry {
    struct Record {
        DeviceId id;
        std::shared_ptr<BlockDevice> dev;
        DeviceInfo info;
        std::mutex io;
        bool online { true };
        size_t active {};
        size_t mount_refs {};
    };
    mutable std::mutex mutex_;
    std::map<uint32_t, std::shared_ptr<Record>> records_;
    uint32_t next_ { 1 };

public:
    Error register_device(std::shared_ptr<BlockDevice>, DeviceId&);
    Error unregister_device(DeviceId);
    Error pin_mount(DeviceId);
    Error unpin_mount(DeviceId);
    Error inspect(DeviceId, DeviceSnapshot&) const;
    Error read(DeviceId, Request, uint8_t*, size_t);
    Error write(DeviceId, Request, uint8_t const*, size_t);
    std::vector<DeviceSnapshot> list() const;
};
struct Partition {
    DeviceId device;
    uint64_t first_lba {}, block_count {};
    std::array<uint8_t, 16> type_guid {}, unique_guid {};
    uint8_t mbr_type {};
    bool read_only {};
};
enum class PartitionTable { none,
    mbr,
    gpt };
struct PartitionScan {
    PartitionTable table { PartitionTable::none };
    std::vector<Partition> partitions;
};
class PartitionManager {
    DeviceRegistry& r_;

public:
    explicit PartitionManager(DeviceRegistry& r)
        : r_(r)
    {
    }
    Error scan(DeviceId, PartitionScan&);
    static uint32_t crc32(uint8_t const*, size_t);
};
struct FilesystemInstance {
    virtual ~FilesystemInstance() = default;
    virtual std::string_view type() const noexcept = 0;
    // Drivers expose their actual VFS filesystem; null means not VFS-adaptable.
    virtual std::shared_ptr<exile::vfs::Filesystem> vfs_filesystem() const noexcept { return {}; }
};
class FilesystemDriver {
public:
    virtual ~FilesystemDriver() = default;
    virtual std::string_view type() const noexcept = 0;
    virtual int probe(DeviceId, Partition const&, DeviceRegistry&) = 0;
    virtual Error mount(DeviceId, Partition const&, DeviceRegistry&, std::shared_ptr<FilesystemInstance>&) = 0;
};
class FilesystemRegistry {
    mutable std::mutex mutex_;
    std::map<std::string, std::shared_ptr<FilesystemDriver>, std::less<>> drivers_;

public:
    Error register_driver(std::shared_ptr<FilesystemDriver>);
    std::shared_ptr<FilesystemDriver> identify(DeviceId, Partition const&, DeviceRegistry&, Error&) const;
    std::vector<std::string> types() const;
};
class VfsMountApi {
public:
    virtual ~VfsMountApi() = default;
    virtual Error mount(std::string_view, std::shared_ptr<FilesystemInstance>, bool) = 0;
    virtual Error unmount(std::string_view) = 0;
};
struct MountedVolume {
    DeviceId device;
    Partition partition;
    std::string target, filesystem;
    bool read_only {};
};
class StorageManager {
    DeviceRegistry& devices_;
    PartitionManager& partitions_;
    FilesystemRegistry& filesystems_;
    VfsMountApi& vfs_;
    mutable std::mutex mutex_;
    std::mutex operation_mutex_;
    std::map<std::string, MountedVolume, std::less<>> mounts_;
    std::map<std::string, std::shared_ptr<FilesystemInstance>, std::less<>> instances_;

public:
    StorageManager(DeviceRegistry&, PartitionManager&, FilesystemRegistry&, VfsMountApi&);
    Error mount(DeviceId, Partition const&, std::string, bool);
    Error unmount(std::string_view);
    Error remove_device(DeviceId);
    std::vector<MountedVolume> mounted() const;
};
class PartitionDevice {
    DeviceRegistry& r_;
    Partition p_;

public:
    PartitionDevice(DeviceRegistry& r, Partition p)
        : r_(r)
        , p_(p)
    {
    }
    Error read(uint64_t, uint32_t, uint8_t*, size_t);
    Error write(uint64_t, uint32_t, uint8_t const*, size_t);
};
}

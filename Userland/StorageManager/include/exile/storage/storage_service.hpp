#pragma once

#include <exile/storage/storage_manager.hpp>

namespace exile::storage {

// User-space storage control-plane facade. A future IPC server can translate bounded
// messages into these calls without giving clients direct access to device objects.
class StorageService {
public:
    static constexpr std::size_t maximum_mount_path = 4096;

    StorageService(DeviceRegistry&, PartitionManager&, StorageManager&);

    std::vector<DeviceSnapshot> list_devices() const;
    Error inspect_device(DeviceId, DeviceSnapshot&) const;
    Error scan_partitions(DeviceId, PartitionScan&) const;
    Error mount_partition(DeviceId, std::size_t partition_index, std::string_view target, bool read_only = false);
    Error unmount(std::string_view target);
    Error remove_device(DeviceId);
    std::vector<MountedVolume> mounted_volumes() const;

private:
    static bool valid_mount_path(std::string_view) noexcept;

    DeviceRegistry& devices_;
    PartitionManager& partitions_;
    StorageManager& manager_;
};

} // namespace exile::storage

#include <exile/storage/storage_service.hpp>

namespace exile::storage {

StorageService::StorageService(DeviceRegistry& devices, PartitionManager& partitions, StorageManager& manager)
    : devices_(devices)
    , partitions_(partitions)
    , manager_(manager)
{
}

std::vector<DeviceSnapshot> StorageService::list_devices() const
{
    return devices_.list();
}

Error StorageService::inspect_device(DeviceId id, DeviceSnapshot& snapshot) const
{
    return devices_.inspect(id, snapshot);
}

Error StorageService::scan_partitions(DeviceId id, PartitionScan& scan) const
{
    return partitions_.scan(id, scan);
}

bool StorageService::valid_mount_path(std::string_view path) noexcept
{
    if (path.empty() || path.size() > maximum_mount_path || path.front() != '/' || path == "/")
        return false;

    if (path.find('\0') != std::string_view::npos)
        return false;

    std::size_t start = 1;
    while (start <= path.size()) {
        auto end = path.find('/', start);
        if (end == std::string_view::npos)
            end = path.size();
        auto component = path.substr(start, end - start);
        if (component.empty() || component == "." || component == "..")
            return false;
        if (end == path.size())
            break;
        start = end + 1;
    }
    return true;
}

Error StorageService::mount_partition(DeviceId id, std::size_t partition_index, std::string_view target, bool read_only)
{
    if (!valid_mount_path(target))
        return Error::invalid_argument;

    PartitionScan scan;
    auto error = partitions_.scan(id, scan);
    if (error != Error::ok)
        return error;
    if (partition_index >= scan.partitions.size())
        return Error::not_found;

    try {
        return manager_.mount(id, scan.partitions[partition_index], std::string(target), read_only);
    } catch (std::bad_alloc const&) {
        return Error::unavailable;
    } catch (...) {
        return Error::io;
    }
}

Error StorageService::unmount(std::string_view target)
{
    if (!valid_mount_path(target))
        return Error::invalid_argument;
    return manager_.unmount(target);
}

Error StorageService::remove_device(DeviceId id)
{
    return manager_.remove_device(id);
}

// GCC 15's -fanalyzer currently reports a false positive when a vector
// snapshot is returned through the mutex-protected StorageManager::mounted()
// boundary. The snapshot is populated from fully initialized map values.
// clang-format off
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wanalyzer-use-of-uninitialized-value"
#endif
// clang-format on
std::vector<MountedVolume> StorageService::mounted_volumes() const
{
    return manager_.mounted();
}
// clang-format off
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic pop
#endif
// clang-format on

} // namespace exile::storage

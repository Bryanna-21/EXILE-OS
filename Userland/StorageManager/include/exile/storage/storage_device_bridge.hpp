#pragma once

#include <exile/storage/storage_service.hpp>
#include <map>
#include <vector>

namespace exile::storage {

// One device record produced by a trusted OS discovery source. The source owns
// identity and geometry; the bridge never derives either from a pathname.
struct DiscoveredBlockDevice {
    std::string identity;
    std::string path;
    DeviceInfo info;
};

class BlockDeviceDiscovery {
public:
    virtual ~BlockDeviceDiscovery() = default;
    virtual Error enumerate(std::vector<DiscoveredBlockDevice>&) = 0;
};

// Connects trusted discovery records to the POSIX I/O backend and ESM registry.
// refresh() is serialized by its caller; it is not an IPC endpoint or daemon.
class StorageDeviceBridge {
public:
    StorageDeviceBridge(DeviceRegistry&, StorageService&);

    // Adds newly discovered devices and removes devices absent from a complete
    // successful enumeration. A mounted disappeared device remains registered
    // and refresh returns busy until its volumes are unmounted.
    Error refresh(BlockDeviceDiscovery&);

    std::size_t device_count() const noexcept { return devices_.size(); }

private:
    struct Entry {
        DeviceId id;
        std::string path;
        DeviceInfo info;
    };

    static bool valid_record(DiscoveredBlockDevice const&) noexcept;
    static bool same_info(DeviceInfo const&, DeviceInfo const&) noexcept;

    DeviceRegistry& registry_;
    StorageService& service_;
    std::map<std::string, Entry, std::less<>> devices_;
};

} // namespace exile::storage

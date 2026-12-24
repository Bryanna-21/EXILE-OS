#include <exile/storage/storage_device_bridge.hpp>
#include <exile/storage/posix_block_device.hpp>

#include <algorithm>
#include <new>
#include <set>
#include <utility>

namespace exile::storage {

StorageDeviceBridge::StorageDeviceBridge(DeviceRegistry& registry, StorageService& service)
    : registry_(registry)
    , service_(service)
{
}

bool StorageDeviceBridge::valid_record(DiscoveredBlockDevice const& device) noexcept
{
    return !device.identity.empty()
        && device.identity.size() <= 256
        && device.identity.find('\0') == std::string::npos
        && !device.path.empty()
        && device.path.front() == '/'
        && device.path.find('\0') == std::string::npos
        && !device.info.name.empty()
        && device.info.name.size() <= 256
        && device.info.name.find('\0') == std::string::npos;
}

bool StorageDeviceBridge::same_info(DeviceInfo const& left, DeviceInfo const& right) noexcept
{
    return left.name == right.name
        && left.block_size == right.block_size
        && left.block_count == right.block_count
        && left.read_only == right.read_only
        && left.removable == right.removable;
}

Error StorageDeviceBridge::refresh(BlockDeviceDiscovery& discovery)
{
    std::vector<DiscoveredBlockDevice> discovered;
    auto error = discovery.enumerate(discovered);
    if (error != Error::ok)
        return error;

    std::set<std::string, std::less<>> identities;
    std::set<std::string, std::less<>> paths;
    for (auto const& device : discovered) {
        if (!valid_record(device))
            return Error::invalid_argument;
        if (!identities.insert(device.identity).second || !paths.insert(device.path).second)
            return Error::duplicate;

        auto existing = devices_.find(device.identity);
        if (existing != devices_.end()) {
            if (existing->second.path != device.path || !same_info(existing->second.info, device.info))
                return Error::busy;
        }
    }

    struct Pending {
        std::string identity;
        std::shared_ptr<PosixBlockDevice> device;
    };
    std::vector<Pending> pending;
    try {
        for (auto const& device : discovered) {
            if (devices_.find(device.identity) != devices_.end())
                continue;
            std::shared_ptr<PosixBlockDevice> backend;
            error = PosixBlockDevice::open(device.path, device.info, backend);
            if (error != Error::ok)
                return error;
            pending.push_back({ device.identity, std::move(backend) });
        }
    } catch (std::bad_alloc const&) {
        return Error::unavailable;
    }

    std::vector<std::pair<std::size_t, DeviceId>> registered;
    try {
        registered.reserve(pending.size());
        for (std::size_t index = 0; index < pending.size(); ++index) {\n            auto& item = pending[index];
            DeviceId id;
            error = registry_.register_device(item.device, id);
            if (error != Error::ok) {
                for (auto const& added : registered)
                    (void)registry_.unregister_device(added.second);
                return error;
            }
            registered.emplace_back(index, id);
        }

        for (auto const& added : registered) {
            auto pending_device = std::find_if(pending.begin(), pending.end(), [&](Pending const& item) {
                return item.identity == added.first;
            });
            auto discovered_device = std::find_if(discovered.begin(), discovered.end(), [&](DiscoveredBlockDevice const& item) {
                return item.identity == added.first;
            });
            if (pending_device == pending.end() || discovered_device == discovered.end()) {
                for (auto const& rollback : registered)
                    (void)registry_.unregister_device(rollback.second);
                return Error::io;
            }
            devices_.emplace(added.first, Entry { added.second, discovered_device->path, pending_device->device->info() });
        }
    } catch (std::bad_alloc const&) {
        for (auto const& added : registered) {
            devices_.erase(pending[added.first].identity);
            (void)registry_.unregister_device(added.second);
        }
        return Error::unavailable;
    }

    for (auto it = devices_.begin(); it != devices_.end();) {
        if (identities.find(it->first) != identities.end()) {
            ++it;
            continue;
        }
        error = service_.remove_device(it->second.id);
        if (error != Error::ok)
            return error;
        it = devices_.erase(it);
    }
    return Error::ok;
}

} // namespace exile::storage

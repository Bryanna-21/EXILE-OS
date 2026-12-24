#include <exile/storage/storage_device_bridge.hpp>
#include <exile/storage/posix_block_device.hpp>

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
        std::string path;
        DeviceInfo info;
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
            pending.push_back({ device.identity, device.path, device.info, std::move(backend) });
        }
    } catch (std::bad_alloc const&) {
        return Error::unavailable;
    }

    // Register only after every new backend has opened successfully. If registry
    // insertion fails, remove all additions from this refresh before returning.
    std::vector<std::pair<std::size_t, DeviceId>> registered;
    try {
        registered.reserve(pending.size());
        for (std::size_t index = 0; index < pending.size(); ++index) {
            DeviceId id;
            error = registry_.register_device(pending[index].device, id);
            if (error != Error::ok) {
                bool rollback_ok = true;
                for (auto const& added : registered)
                    rollback_ok = registry_.unregister_device(added.second) == Error::ok && rollback_ok;
                return rollback_ok ? error : Error::io;
            }
            registered.emplace_back(index, id);
        }

        for (auto const& added : registered) {
            auto const& item = pending[added.first];
            devices_.emplace(item.identity, Entry { added.second, item.path, item.info });
        }
    } catch (std::bad_alloc const&) {
        bool rollback_ok = true;
        for (auto const& added : registered) {
            devices_.erase(pending[added.first].identity);
            rollback_ok = registry_.unregister_device(added.second) == Error::ok && rollback_ok;
        }
        return rollback_ok ? Error::unavailable : Error::io;
    }

    // A disappeared but mounted device remains registered; StorageManager is the
    // authority that prevents removal while a filesystem still owns the device.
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

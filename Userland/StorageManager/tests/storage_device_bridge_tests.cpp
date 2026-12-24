#include <exile/storage/storage_device_bridge.hpp>

#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <fcntl.h>
#include <string>
#include <unistd.h>
#include <vector>

using namespace exile::storage;

struct Vfs final : VfsMountApi {
    Error mount(std::string_view, std::shared_ptr<FilesystemInstance>, bool) override { return Error::ok; }
    Error unmount(std::string_view) override { return Error::ok; }
};

struct Discovery final : BlockDeviceDiscovery {
    Error result { Error::ok };
    std::vector<DiscoveredBlockDevice> devices;

    Error enumerate(std::vector<DiscoveredBlockDevice>& output) override
    {
        if (result != Error::ok)
            return result;
        output = devices;
        return Error::ok;
    }
};

int main()
{
    char image_path[] = "/tmp/exile-storage-bridge-XXXXXX";
    int fd = ::mkstemp(image_path);
    assert(fd >= 0);
    assert(::ftruncate(fd, 128 * 512) == 0);
    assert(::close(fd) == 0);

    DeviceRegistry registry;
    PartitionManager partitions(registry);
    FilesystemRegistry filesystems;
    Vfs vfs;
    StorageManager manager(registry, partitions, filesystems, vfs);
    StorageService service(registry, partitions, manager);
    StorageDeviceBridge bridge(registry, service);

    Discovery discovery;
    discovery.devices.push_back({
        "pci:0000:00:04.0",
        image_path,
        { "virtio0", 512, 128, false, true },
    });

    assert(bridge.refresh(discovery) == Error::ok);
    assert(bridge.device_count() == 1);
    auto listed = service.list_devices();
    assert(listed.size() == 1);
    assert(listed[0].info.name == "virtio0");
    assert(listed[0].info.block_size == 512);
    assert(listed[0].info.block_count == 128);

    // Repeated enumeration is idempotent and does not register a second device.
    assert(bridge.refresh(discovery) == Error::ok);
    assert(service.list_devices().size() == 1);

    // A failed scan is not interpreted as an empty bus and cannot remove devices.
    discovery.result = Error::io;
    assert(bridge.refresh(discovery) == Error::io);
    assert(service.list_devices().size() == 1);
    discovery.result = Error::ok;

    // Duplicate identities in one provider snapshot are rejected before mutation.
    discovery.devices.push_back(discovery.devices.front());
    assert(bridge.refresh(discovery) == Error::duplicate);
    assert(service.list_devices().size() == 1);
    discovery.devices.pop_back();

    // Identity reuse with changed geometry/path is not silently rebound.
    discovery.devices.front().info.block_count = 64;
    assert(bridge.refresh(discovery) == Error::busy);
    assert(service.list_devices().size() == 1);
    discovery.devices.front().info.block_count = 128;

    // A complete empty scan removes the device through StorageService.
    discovery.devices.clear();
    assert(bridge.refresh(discovery) == Error::ok);
    assert(bridge.device_count() == 0);
    assert(service.list_devices().empty());

    assert(::unlink(image_path) == 0);
    std::puts("StorageDeviceBridge tests passed");
}

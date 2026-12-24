#include <algorithm>\n#include <cassert>
#include <cstring>
#include <exile/storage/storage_service.hpp>
#include <iostream>
#include <vector>

using namespace exile::storage;

struct Disk final : BlockDevice {
    DeviceInfo info() const override { return { "service-disk", 512, 128, false, true }; }
    std::vector<std::uint8_t> bytes = std::vector<std::uint8_t>(128 * 512);
    Error read(Request request, std::uint8_t* output, std::size_t size) override
    {
        std::memcpy(output, bytes.data() + request.lba * 512, size);
        return Error::ok;
    }
    Error write(Request request, std::uint8_t const* input, std::size_t size) override
    {
        std::memcpy(bytes.data() + request.lba * 512, input, size);
        return Error::ok;
    }
    void make_mbr()
    {
        bytes[510] = 0x55;
        bytes[511] = 0xaa;
        bytes[450] = 0x0b;
        bytes[454] = 1;
        bytes[458] = 100;
    }
};

struct Instance final : FilesystemInstance {
    std::string_view type() const noexcept override { return "service-testfs"; }
};
struct Driver final : FilesystemDriver {
    std::string_view type() const noexcept override { return "service-testfs"; }
    int probe(DeviceId, Partition const&, DeviceRegistry&) override { return 100; }
    Error mount(DeviceId, Partition const&, DeviceRegistry&, std::shared_ptr<FilesystemInstance>& out) override
    {
        out = std::make_shared<Instance>();
        return Error::ok;
    }
};
struct Vfs final : VfsMountApi {
    std::vector<std::string> paths;
    Error mount(std::string_view path, std::shared_ptr<FilesystemInstance>, bool) override
    {
        paths.emplace_back(path);
        return Error::ok;
    }
    Error unmount(std::string_view path) override
    {
        auto it = std::find(paths.begin(), paths.end(), path);
        if (it == paths.end())
            return Error::not_mounted;
        paths.erase(it);
        return Error::ok;
    }
};

int main()
{
    DeviceRegistry devices;
    PartitionManager partitions(devices);
    FilesystemRegistry filesystems;
    Vfs vfs;
    StorageManager manager(devices, partitions, filesystems, vfs);
    StorageService service(devices, partitions, manager);

    auto disk = std::make_shared<Disk>();
    disk->make_mbr();
    DeviceId id;
    assert(devices.register_device(disk, id) == Error::ok);
    assert(filesystems.register_driver(std::make_shared<Driver>()) == Error::ok);

    auto listed = service.list_devices();
    assert(listed.size() == 1 && listed[0].id == id);
    DeviceSnapshot snapshot;
    assert(service.inspect_device(id, snapshot) == Error::ok);
    assert(snapshot.info.name == "service-disk");

    PartitionScan scan;
    assert(service.scan_partitions(id, scan) == Error::ok);
    assert(scan.table == PartitionTable::mbr && scan.partitions.size() == 1);
    assert(service.mount_partition(id, 1, "/mnt/disk") == Error::not_found);
    assert(service.mount_partition(id, 0, "mnt/disk") == Error::invalid_argument);
    assert(service.mount_partition(id, 0, "/mnt/../root") == Error::invalid_argument);
    assert(service.mount_partition(id, 0, "/mnt//disk") == Error::invalid_argument);
    assert(service.mount_partition(id, 0, "/mnt/disk") == Error::ok);
    assert(service.mounted_volumes().size() == 1);
    assert(service.remove_device(id) == Error::busy);
    assert(service.unmount("/mnt/disk") == Error::ok);
    assert(service.mounted_volumes().empty());
    assert(service.remove_device(id) == Error::ok);
    assert(service.inspect_device(id, snapshot) == Error::not_found);

    std::cout << "StorageService tests passed\n";
}

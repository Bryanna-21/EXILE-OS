#include <cassert>
#include <cstring>
#include <exile/storage/vfs_mount_adapter.hpp>
#include <iostream>
#include <thread>
#include <vector>

using namespace exile::storage;
using exile::vfs::Credentials;
using exile::vfs::FilesystemCapabilities;
using exile::vfs::MemoryFilesystem;
using exile::vfs::Vfs;

struct Disk final : BlockDevice {
    DeviceInfo info() const override { return { "adapter-disk", 512, 128, false, true }; }
    std::vector<std::uint8_t> bytes = std::vector<std::uint8_t>(128 * 512);
    Error read(Request q, std::uint8_t* out, std::size_t n) override
    {
        std::memcpy(out, bytes.data() + q.lba * 512, n);
        return Error::ok;
    }
    Error write(Request q, std::uint8_t const* in, std::size_t n) override
    {
        std::memcpy(bytes.data() + q.lba * 512, in, n);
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
struct BareInstance final : FilesystemInstance {
    std::string_view type() const noexcept override { return "exile-bare"; }
};
struct Instance final : VfsFilesystemInstance {
    explicit Instance(std::shared_ptr<exile::vfs::Filesystem> value, bool wrong_type = false)
        : fs(std::move(value))
        , wrong_type(wrong_type)
    {
    }
    std::string_view type() const noexcept override { return wrong_type ? "exile-wrong-type" : fs->type(); }
    std::shared_ptr<exile::vfs::Filesystem> vfs_filesystem() const noexcept override { return fs; }
    std::shared_ptr<exile::vfs::Filesystem> fs;
    bool wrong_type {};
};
struct Driver final : FilesystemDriver {
    std::shared_ptr<Instance> last;
    bool wrong_type {};
    std::string_view type() const noexcept override { return "exile-memfs"; }
    int probe(DeviceId, Partition const&, DeviceRegistry&) override { return 100; }
    Error mount(DeviceId, Partition const&, DeviceRegistry&, std::shared_ptr<FilesystemInstance>& out) override
    {
        last = std::make_shared<Instance>(std::make_shared<MemoryFilesystem>(), wrong_type);
        out = last;
        return Error::ok;
    }
};
int main()
{
    Vfs vfs;
    assert(vfs.register_type("exile-memfs", [] { return std::make_shared<MemoryFilesystem>(); }) == exile::vfs::Error::ok);
    Credentials root { 0, 0, true };
    assert(vfs.mount_new("/", "exile-memfs", {}, root) == exile::vfs::Error::ok);
    assert(vfs.mkdir("/mnt", 0755, root) == exile::vfs::Error::ok);
    assert(vfs.mkdir("/busy", 0755, root) == exile::vfs::Error::ok);

    VfsMountAdapter adapter(vfs, root);
    assert(adapter.register_filesystem_type("exile-memfs") == Error::ok);
    assert(adapter.register_filesystem_type("exile-explicit-only") == Error::ok);
    assert(vfs.mount_new("/factory", "exile-explicit-only", {}, root) == exile::vfs::Error::io);
    assert(adapter.mount("/mnt", std::make_shared<BareInstance>(), false) == Error::unsupported);
    auto mismatched_instance = std::make_shared<Instance>(std::make_shared<MemoryFilesystem>(), true);
    assert(adapter.mount("/mnt", mismatched_instance, false) == Error::invalid_argument);
    assert(adapter.mounted_count() == 0);

    DeviceRegistry devices;
    PartitionManager partitions(devices);
    FilesystemRegistry drivers;
    auto disk = std::make_shared<Disk>();
    disk->make_mbr();
    DeviceId id;
    assert(devices.register_device(disk, id) == Error::ok);
    auto driver = std::make_shared<Driver>();
    assert(drivers.register_driver(driver) == Error::ok);
    PartitionScan scan;
    assert(partitions.scan(id, scan) == Error::ok && scan.partitions.size() == 1);
    StorageManager manager(devices, partitions, drivers, adapter);

    // An ESM driver cannot return a volume instance with a different type.
    driver->wrong_type = true;
    assert(manager.mount(id, scan.partitions[0], "/mnt", false) == Error::invalid_argument);
    assert(devices.unregister_device(id) == Error::ok);
    assert(devices.register_device(disk, id) == Error::ok);
    assert(partitions.scan(id, scan) == Error::ok);
    driver->wrong_type = false;

    // VFS failure rolls back adapter state and the registry mount pin.
    assert(manager.mount(id, scan.partitions[0], "/missing/child", false) == Error::not_found);
    assert(adapter.mounted_count() == 0);
    assert(devices.unregister_device(id) == Error::ok);
    assert(devices.register_device(disk, id) == Error::ok);
    assert(partitions.scan(id, scan) == Error::ok);

    assert(manager.mount(id, scan.partitions[0], "/mnt", true) == Error::ok);
    assert(manager.mount(id, scan.partitions[0], "/mnt", false) == Error::already_mounted);
    std::weak_ptr<Instance> retained = driver->last;
    driver->last.reset();
    assert(!retained.expired());
    assert(adapter.mounted_count() == 1);
    assert(manager.remove_device(id) == Error::busy);
    assert(devices.unregister_device(id) == Error::busy);

    assert(manager.mount(id, scan.partitions[0], "/busy", false) == Error::ok);
    exile::vfs::Handle held;
    exile::vfs::OpenOptions options;
    options.create = true;
    options.access = exile::vfs::Access::read_write;
    assert(vfs.open("/busy/held", options, root, held) == exile::vfs::Error::ok);
    assert(manager.unmount("/busy") == Error::busy);
    assert(adapter.mounted_count() == 2);
    assert(vfs.close(held) == exile::vfs::Error::ok);

    FilesystemCapabilities capabilities;
    assert(vfs.filesystem_capabilities("/mnt", capabilities, root) == exile::vfs::Error::ok);
    assert(!capabilities.write && !capabilities.create && !capabilities.remove
        && !capabilities.rename && !capabilities.truncate);
    assert(manager.unmount("/mnt") == Error::ok);
    assert(retained.expired());
    assert(manager.unmount("/mnt") == Error::not_mounted);
    assert(manager.unmount("/busy") == Error::ok);
    assert(adapter.mounted_count() == 0);
    VfsMountAdapter denied_adapter(vfs, Credentials { 100, 100, false });
    assert(denied_adapter.register_filesystem_type("exile-memfs") == Error::ok);
    auto denied_instance = std::make_shared<Instance>(std::make_shared<MemoryFilesystem>());
    assert(denied_adapter.mount("/mnt", denied_instance, false) == Error::unavailable);
    assert(denied_adapter.mounted_count() == 0);

    for (int i = 0; i < 8; ++i) {
        assert(manager.mount(id, scan.partitions[0], "/mnt", false) == Error::ok);
        assert(manager.unmount("/mnt") == Error::ok);
    }
    std::vector<std::thread> threads;
    for (int i = 0; i < 4; ++i) {
        threads.emplace_back([&] {
            for (int j = 0; j < 20; ++j) {
                auto result = manager.mount(id, scan.partitions[0], "/mnt", false);
                if (result == Error::ok)
                    assert(manager.unmount("/mnt") == Error::ok);
                else
                    assert(result == Error::already_mounted || result == Error::busy);
            }
        });
    }
    for (auto& thread : threads)
        thread.join();
    assert(adapter.mounted_count() == 0);
    std::weak_ptr<Instance> lifetime = driver->last;
    driver->last.reset();
    assert(lifetime.expired());
    assert(manager.remove_device(id) == Error::ok);
    std::cout << "ESM/VFS adapter tests passed\n";
}

#include <algorithm>
#include <cassert>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <memory>
#include <limits>
#include <string>
#include <vector>

#include <exile/storage/fat32.hpp>
#include <exile/storage/vfs_mount_adapter.hpp>
#include <exile/vfs/vfs.hpp>

using namespace exile::storage;
using namespace exile::storage::fat32;
using exile::vfs::Access;
using exile::vfs::Credentials;
using exile::vfs::DirEntry;
using exile::vfs::FilesystemCapabilities;
using exile::vfs::Handle;
using exile::vfs::MemoryFilesystem;
using exile::vfs::Metadata;
using exile::vfs::NodeType;
using exile::vfs::OpenOptions;
using exile::vfs::SeekWhence;
using exile::vfs::Vfs;

namespace {
void put16(std::vector<std::uint8_t>& b, std::size_t p, std::uint16_t v)
{
    b[p] = static_cast<std::uint8_t>(v);
    b[p + 1] = static_cast<std::uint8_t>(v >> 8);
}
void put32(std::vector<std::uint8_t>& b, std::size_t p, std::uint32_t v)
{
    put16(b, p, static_cast<std::uint16_t>(v));
    put16(b, p + 2, static_cast<std::uint16_t>(v >> 16));
}
struct ImageDisk final : BlockDevice {
    static constexpr std::uint32_t sectors = 66582;
    std::vector<std::uint8_t> image = std::vector<std::uint8_t>(std::size_t(sectors) * 512);
    DeviceInfo info() const override { return { "fat32-test", 512, sectors, false, true }; }
    Error read(Request q, std::uint8_t* out, std::size_t bytes) override
    {
        if (!q.blocks || q.lba > sectors || q.blocks > sectors - q.lba
            || bytes != std::size_t(q.blocks) * 512 || !out)
            return Error::out_of_range;
        std::memcpy(out, image.data() + std::size_t(q.lba) * 512, bytes);
        return Error::ok;
    }
    Error write(Request, std::uint8_t const*, std::size_t) override
    {
        return Error::read_only;
    }
    void build()
    {
        // MBR: one FAT32 LBA partition at sector 1.
        auto* mbr = image.data();
        mbr[446 + 4] = 0x0c;
        put32(image, 446 + 8, 1);
        put32(image, 446 + 12, sectors - 1);
        mbr[510] = 0x55;
        mbr[511] = 0xaa;

        constexpr std::uint32_t total = sectors - 1;
        constexpr std::uint32_t reserved = 32;
        constexpr std::uint32_t fat_sectors = 512;
        constexpr std::uint32_t data_start = reserved + 2 * fat_sectors;
        auto boot = std::size_t(1) * 512;
        put16(image, boot + 11, 512);
        image[boot + 13] = 1;
        put16(image, boot + 14, reserved);
        image[boot + 16] = 2;
        put16(image, boot + 17, 0);
        put16(image, boot + 19, 0);
        put16(image, boot + 22, 0);
        image[boot + 21] = 0xf8;
        put32(image, boot + 32, total);
        put32(image, boot + 36, fat_sectors);
        put16(image, boot + 40, 0);
        put16(image, boot + 42, 0);
        put32(image, boot + 44, 2);
        put16(image, boot + 48, 1);
        image[boot + 66] = 0x29;
        image[boot + 510] = 0x55;
        image[boot + 511] = 0xaa;

        auto const fat0 = std::size_t(1 + reserved) * 512;
        auto const fat1 = fat0 + std::size_t(fat_sectors) * 512;
        for (auto base : { fat0, fat1 }) {
            put32(image, base, 0x0ffffff8);
            put32(image, base + 4, 0x0fffffff);
            put32(image, base + 8, 0x0fffffff);
            put32(image, base + 12, 5);
            put32(image, base + 20, 0x0fffffff);
        }
        auto const root = std::size_t(1 + data_start) * 512;
        std::memcpy(image.data() + root, "HELLO   TXT", 11);
        image[root + 11] = 0x20;
        put16(image, root + 20, 0);
        put16(image, root + 26, 3);
        put32(image, root + 28, 600);
        image[root + 32] = 0;
        auto const file = std::size_t(1 + data_start + 1) * 512;
        std::fill(image.begin() + file, image.begin() + file + 512, 'a');
        std::memcpy(image.data() + file, "hello", 5);
        auto const fragmented = std::size_t(1 + data_start + 3) * 512;
        std::fill(image.begin() + fragmented, image.begin() + fragmented + 512, 'b');
    }
};
bool integration_read_and_read_only()
{
    auto disk = std::make_shared<ImageDisk>();
    disk->build();
    DeviceRegistry devices;
    DeviceId id;
    assert(devices.register_device(disk, id) == Error::ok);
    PartitionManager partitions(devices);
    PartitionScan scan;
    assert(partitions.scan(id, scan) == Error::ok && scan.partitions.size() == 1);

    FilesystemRegistry drivers;
    assert(drivers.register_driver(std::make_shared<Driver>()) == Error::ok);
    Vfs vfs;
    Credentials root { 0, 0, true };
    assert(vfs.register_type("exile-memfs", [] { return std::make_shared<MemoryFilesystem>(); }) == exile::vfs::Error::ok);
    assert(vfs.mount_new("/", "exile-memfs", {}, root) == exile::vfs::Error::ok);
    assert(vfs.mkdir("/mnt", 0755, root) == exile::vfs::Error::ok);
    VfsMountAdapter adapter(vfs, root);
    assert(adapter.register_filesystem_type("fat32") == Error::ok);
    StorageManager manager(devices, partitions, drivers, adapter);
    assert(manager.mount(id, scan.partitions[0], "/mnt", false) == Error::ok);

    Metadata metadata;
    assert(vfs.stat("/mnt/HELLO.TXT", metadata, root) == exile::vfs::Error::ok);
    assert(metadata.type == NodeType::regular && metadata.size == 600);
    Handle handle;
    OpenOptions options;
    options.access = Access::read_only;
    assert(vfs.open("/mnt/hello.txt", options, root, handle) == exile::vfs::Error::ok);
    char data[8] {};
    std::size_t done = 0;
    assert(vfs.read(handle, data, 5, done) == exile::vfs::Error::ok);
    assert(done == 5 && std::string(data, done) == "hello");
    std::uint64_t position = 0;
    assert(vfs.seek(handle, 510, SeekWhence::begin, position) == exile::vfs::Error::ok);
    assert(position == 510);
    char boundary[10] {};
    assert(vfs.read(handle, boundary, sizeof(boundary), done) == exile::vfs::Error::ok);
    assert(done == sizeof(boundary));
    assert(boundary[0] == 'a' && boundary[1] == 'a'
        && std::string(boundary + 2, 8) == "bbbbbbbb");
    assert(vfs.close(handle) == exile::vfs::Error::ok);
    std::vector<DirEntry> entries;
    assert(vfs.enumerate("/mnt", entries, root) == exile::vfs::Error::ok);
    assert(entries.size() == 1 && entries[0].name == "HELLO.TXT");
    options.access = Access::read_write;
    assert(vfs.open("/mnt/HELLO.TXT", options, root, handle) == exile::vfs::Error::read_only);
    FilesystemCapabilities capabilities;
    assert(vfs.filesystem_capabilities("/mnt", capabilities, root) == exile::vfs::Error::ok);
    assert(capabilities.read && !capabilities.write && !capabilities.create
        && !capabilities.remove && !capabilities.rename && !capabilities.truncate
        && capabilities.persistent && capabilities.block_backed);
    assert(manager.unmount("/mnt") == Error::ok);
    assert(manager.remove_device(id) == Error::ok);
    return true;
}
struct FileImageDisk final : BlockDevice {
    explicit FileImageDisk(std::filesystem::path path)
        : path(std::move(path))
    {
    }

    DeviceInfo info() const override
    {
        return { "fat32-file-image", 512, ImageDisk::sectors, true, false };
    }

    Error read(Request request, std::uint8_t* out, std::size_t bytes) override
    {
        if (!request.blocks || request.lba > ImageDisk::sectors
            || request.blocks > ImageDisk::sectors - request.lba
            || bytes != std::size_t(request.blocks) * 512 || !out)
            return Error::out_of_range;

        std::ifstream image(path, std::ios::binary);
        if (!image)
            return Error::io;
        auto const offset = request.lba * 512;
        if (offset > static_cast<std::uint64_t>(std::numeric_limits<std::streamoff>::max()))
            return Error::out_of_range;
        image.seekg(static_cast<std::streamoff>(offset));
        if (!image)
            return Error::io;
        image.read(reinterpret_cast<char*>(out), static_cast<std::streamsize>(bytes));
        return image && static_cast<std::size_t>(image.gcount()) == bytes
            ? Error::ok
            : Error::io;
    }

    Error write(Request, std::uint8_t const*, std::size_t) override
    {
        return Error::read_only;
    }

    std::filesystem::path path;
};

bool file_backed_image_mount_read()
{
    auto fixture = std::make_shared<ImageDisk>();
    fixture->build();

    auto const stamp = std::chrono::steady_clock::now().time_since_epoch().count();
    auto const path = std::filesystem::temp_directory_path()
        / ("exile-fat32-runtime-" + std::to_string(stamp) + ".img");
    struct RemoveImage {
        std::filesystem::path path;
        ~RemoveImage()
        {
            std::error_code error;
            std::filesystem::remove(path, error);
        }
    } cleanup { path };

    {
        std::ofstream output(path, std::ios::binary | std::ios::trunc);
        if (!output)
            return false;
        output.write(reinterpret_cast<char const*>(fixture->image.data()),
            static_cast<std::streamsize>(fixture->image.size()));
        output.flush();
        if (!output)
            return false;
    }
    auto const image_size = std::filesystem::file_size(path);
    if (image_size != fixture->image.size())
        return false;

    auto disk = std::make_shared<FileImageDisk>(path);
    DeviceRegistry devices;
    DeviceId id;
    assert(devices.register_device(disk, id) == Error::ok);
    PartitionManager partitions(devices);
    PartitionScan scan;
    assert(partitions.scan(id, scan) == Error::ok && scan.partitions.size() == 1);

    FilesystemRegistry drivers;
    assert(drivers.register_driver(std::make_shared<Driver>()) == Error::ok);
    Vfs vfs;
    Credentials root { 0, 0, true };
    assert(vfs.register_type("exile-memfs", [] { return std::make_shared<MemoryFilesystem>(); }) == exile::vfs::Error::ok);
    assert(vfs.mount_new("/", "exile-memfs", {}, root) == exile::vfs::Error::ok);
    assert(vfs.mkdir("/disk", 0755, root) == exile::vfs::Error::ok);
    VfsMountAdapter adapter(vfs, root);
    assert(adapter.register_filesystem_type("fat32") == Error::ok);
    StorageManager manager(devices, partitions, drivers, adapter);
    assert(manager.mount(id, scan.partitions[0], "/disk", true) == Error::ok);

    Metadata metadata;
    assert(vfs.stat("/disk/HELLO.TXT", metadata, root) == exile::vfs::Error::ok);
    assert(metadata.type == NodeType::regular && metadata.size == 600);
    Handle handle;
    OpenOptions options;
    options.access = Access::read_only;
    assert(vfs.open("/disk/HELLO.TXT", options, root, handle) == exile::vfs::Error::ok);
    char data[5] {};
    std::size_t done = 0;
    assert(vfs.read(handle, data, sizeof(data), done) == exile::vfs::Error::ok);
    assert(done == sizeof(data) && std::string(data, done) == "hello");
    assert(vfs.close(handle) == exile::vfs::Error::ok);

    std::vector<DirEntry> entries;
    assert(vfs.enumerate("/disk", entries, root) == exile::vfs::Error::ok);
    assert(entries.size() == 1 && entries[0].name == "HELLO.TXT");
    FilesystemCapabilities capabilities;
    assert(vfs.filesystem_capabilities("/disk", capabilities, root) == exile::vfs::Error::ok);
    assert(capabilities.read && !capabilities.write && !capabilities.create
        && capabilities.persistent && capabilities.block_backed);
    assert(manager.unmount("/disk") == Error::ok);
    assert(manager.remove_device(id) == Error::ok);
    std::cout << "FAT32 file-backed disk-image integration passed\\n";
    return true;
}

bool cyclic_cluster_chain_rejected()
{
    auto disk = std::make_shared<ImageDisk>();
    disk->build();
    auto const fat0 = std::size_t(1 + 32) * 512;
    auto const fat1 = fat0 + std::size_t(512) * 512;
    put32(disk->image, fat0 + 12, 3);
    put32(disk->image, fat1 + 12, 3);

    DeviceRegistry devices;
    DeviceId id;
    assert(devices.register_device(disk, id) == Error::ok);
    PartitionManager partitions(devices);
    PartitionScan scan;
    assert(partitions.scan(id, scan) == Error::ok && scan.partitions.size() == 1);
    FilesystemRegistry drivers;
    assert(drivers.register_driver(std::make_shared<Driver>()) == Error::ok);

    Vfs vfs;
    Credentials root { 0, 0, true };
    assert(vfs.register_type("exile-memfs", [] { return std::make_shared<MemoryFilesystem>(); }) == exile::vfs::Error::ok);
    assert(vfs.mount_new("/", "exile-memfs", {}, root) == exile::vfs::Error::ok);
    assert(vfs.mkdir("/mnt", 0755, root) == exile::vfs::Error::ok);
    VfsMountAdapter adapter(vfs, root);
    assert(adapter.register_filesystem_type("fat32") == Error::ok);
    StorageManager manager(devices, partitions, drivers, adapter);
    assert(manager.mount(id, scan.partitions[0], "/mnt", false) == Error::ok);

    Handle handle;
    OpenOptions options;
    options.access = Access::read_only;
    assert(vfs.open("/mnt/HELLO.TXT", options, root, handle) == exile::vfs::Error::ok);
    std::uint64_t position = 0;
    assert(vfs.seek(handle, 510, SeekWhence::begin, position) == exile::vfs::Error::ok);
    char data[10] {};
    std::size_t done = 0;
    assert(vfs.read(handle, data, sizeof(data), done) == exile::vfs::Error::io);
    assert(done == 2);
    assert(vfs.close(handle) == exile::vfs::Error::ok);
    assert(manager.unmount("/mnt") == Error::ok);
    return true;
}

bool malformed_volume_rejected()
{
    auto disk = std::make_shared<ImageDisk>();
    disk->build();
    disk->image[512 + 510] = 0;
    DeviceRegistry devices;
    DeviceId id;
    assert(devices.register_device(disk, id) == Error::ok);
    Partition partition;
    partition.device = id;
    partition.first_lba = 1;
    partition.block_count = ImageDisk::sectors - 1;
    Driver driver;
    std::shared_ptr<FilesystemInstance> instance;
    assert(driver.mount(id, partition, devices, instance) == Error::malformed);
    assert(!instance);
    return true;
}
}

int main()
{
    assert(integration_read_and_read_only());
    assert(file_backed_image_mount_read());
    assert(cyclic_cluster_chain_rejected());
    assert(malformed_volume_rejected());
    std::cout << "FAT32 read-only tests passed\n";
}

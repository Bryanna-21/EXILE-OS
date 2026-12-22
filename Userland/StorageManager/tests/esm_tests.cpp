#include <cassert>
#include <cstring>
#include <exile/storage/storage_manager.hpp>
#include <iostream>
#include <thread>
using namespace exile::storage;
struct Mem : BlockDevice {
    DeviceInfo i { "disk0", 512, 128, false, true };
    std::vector<uint8_t> b = std::vector<uint8_t>(65536);
    DeviceInfo info() const override { return i; }
    Error read(Request q, uint8_t* p, size_t n) override
    {
        std::memcpy(p, b.data() + q.lba * 512, n);
        return Error::ok;
    }
    Error write(Request q, uint8_t const* p, size_t n) override
    {
        std::memcpy(b.data() + q.lba * 512, p, n);
        return Error::ok;
    }
};
struct Inst : FilesystemInstance {
    std::string_view type() const noexcept override { return "testfs"; }
};
struct Driver : FilesystemDriver {
    std::string_view type() const noexcept override { return "testfs"; }
    int probe(DeviceId, Partition const&, DeviceRegistry&) override { return 90; }
    Error mount(DeviceId, Partition const&, DeviceRegistry&, std::shared_ptr<FilesystemInstance>& o) override
    {
        o = std::make_shared<Inst>();
        return Error::ok;
    }
};
struct ReentrantDriver : FilesystemDriver {
    FilesystemRegistry& registry;
    explicit ReentrantDriver(FilesystemRegistry& r)
        : registry(r)
    {
    }
    std::string_view type() const noexcept override { return "reentrant"; }
    int probe(DeviceId, Partition const&, DeviceRegistry&) override
    {
        return registry.types().empty() ? 0 : 90;
    }
    Error mount(DeviceId, Partition const&, DeviceRegistry&, std::shared_ptr<FilesystemInstance>& out) override
    {
        out = std::make_shared<Inst>();
        return Error::ok;
    }
};
struct VM : VfsMountApi {
    bool on {};
    Error next { Error::ok };
    Error mount(std::string_view, std::shared_ptr<FilesystemInstance>, bool) override
    {
        if (next != Error::ok)
            return next;
        on = true;
        return Error::ok;
    }
    Error unmount(std::string_view) override
    {
        if (!on)
            return Error::not_mounted;
        on = false;
        return Error::ok;
    }
};
void p32(uint8_t* p, uint32_t v)
{
    for (int i = 0; i < 4; i++)
        p[i] = v >> (8 * i);
}
void p64(uint8_t* p, uint64_t v)
{
    p32(p, v);
    p32(p + 4, v >> 32);
}
void registry()
{
    DeviceRegistry r;
    auto d = std::make_shared<Mem>();
    DeviceId id, dup;
    assert(r.register_device(d, id) == Error::ok);
    assert(r.register_device(d, dup) == Error::duplicate);
    uint8_t b[512] {};
    b[0] = 9;
    assert(r.write(id, { 127, 1 }, b, 512) == Error::ok);
    memset(b, 0, 512);
    assert(r.read(id, { 127, 1 }, b, 512) == Error::ok && b[0] == 9);
    assert(r.read(id, { 128, 1 }, b, 512) == Error::out_of_range);
    assert(r.read(id, { UINT64_MAX, 2 }, b, 512) == Error::overflow);
    assert(r.read(id, { 0, 1 }, b, 511) == Error::buffer_size);
    assert(r.unregister_device(id) == Error::ok);
    assert(r.read(id, { 0, 1 }, b, 512) == Error::not_found);
}
void mbr()
{
    DeviceRegistry r;
    auto d = std::make_shared<Mem>();
    d->b[510] = 0x55;
    d->b[511] = 0xaa;
    auto* p = d->b.data() + 446;
    p[4] = 0x83;
    p32(p + 8, 4);
    p32(p + 12, 20);
    DeviceId id;
    assert(r.register_device(d, id) == Error::ok);
    PartitionManager pm(r);
    PartitionScan s;
    assert(pm.scan(id, s) == Error::ok && s.table == PartitionTable::mbr && s.partitions.size() == 1);
    p32(p + 12, 200);
    assert(pm.scan(id, s) == Error::out_of_range);
}
void gpt()
{
    DeviceRegistry r;
    auto d = std::make_shared<Mem>();
    auto* m = d->b.data();
    m[510] = 0x55;
    m[511] = 0xaa;
    m[450] = 0xee;
    p32(m + 454, 1);
    p32(m + 458, 127);
    auto* h = m + 512;
    memcpy(h, "EFI PART", 8);
    p32(h + 12, 92);
    p64(h + 24, 1);
    p64(h + 32, 127);
    p64(h + 40, 34);
    p64(h + 48, 120);
    p64(h + 72, 2);
    p32(h + 80, 4);
    p32(h + 84, 128);
    auto* t = m + 1024;
    t[0] = 1;
    t[128] = 1;
    p64(t + 32, 40);
    p64(t + 40, 50);
    p64(t + 160, 45);
    p64(t + 168, 60);
    p32(h + 88, PartitionManager::crc32(t, 512));
    p32(h + 16, PartitionManager::crc32(h, 92));
    DeviceId id;
    assert(r.register_device(d, id) == Error::ok);
    PartitionManager pm(r);
    PartitionScan s;
    assert(pm.scan(id, s) == Error::overlap);
    t[0] = 0;
    p32(h + 88, PartitionManager::crc32(t, 512));
    p32(h + 16, 0);
    p32(h + 16, PartitionManager::crc32(h, 92));
    h[30] ^= 1;
    assert(pm.scan(id, s) == Error::checksum);
}
void mount()
{
    DeviceRegistry r;
    auto d = std::make_shared<Mem>();
    DeviceId id;
    assert(r.register_device(d, id) == Error::ok);
    d->b[510] = 0x55;
    d->b[511] = 0xaa;
    auto* entry = d->b.data() + 446;
    entry[4] = 0x83;
    p32(entry + 8, 4);
    p32(entry + 12, 32);
    PartitionManager pm(r);
    PartitionScan scan;
    assert(pm.scan(id, scan) == Error::ok);
    Partition p = scan.partitions[0];
    FilesystemRegistry f;
    assert(f.register_driver(std::make_shared<Driver>()) == Error::ok);
    VM v;
    StorageManager sm(r, pm, f, v);
    assert(sm.mount(id, p, "/data", false) == Error::ok);
    assert(sm.mount(id, p, "/data", false) == Error::already_mounted);
    assert(sm.remove_device(id) == Error::busy);
    assert(sm.unmount("/data") == Error::ok);
    assert(sm.unmount("/data") == Error::not_mounted);
    v.next = Error::io;
    assert(sm.mount(id, p, "/data", false) == Error::io && sm.mounted().empty());
}
void concurrency()
{
    DeviceRegistry r;
    auto d = std::make_shared<Mem>();
    DeviceId id;
    assert(r.register_device(d, id) == Error::ok);
    std::vector<std::thread> v;
    for (int k = 0; k < 8; k++)
        v.emplace_back([&, k] {uint8_t b[512]{};b[0]=k;for(int i=0;i<100;i++){assert(r.write(id,{uint64_t(k),1},b,512)==Error::ok);assert(r.read(id,{uint64_t(k),1},b,512)==Error::ok);} });
    for (auto& t : v)
        t.join();
}
void probe_reentrancy()
{
    DeviceRegistry devices;
    FilesystemRegistry filesystems;
    assert(filesystems.register_driver(std::make_shared<ReentrantDriver>(filesystems)) == Error::ok);
    Error error = Error::ok;
    auto selected = filesystems.identify({}, {}, devices, error);
    assert(selected && error == Error::ok);
}
int main()
{
    probe_reentrancy();
    registry();
    mbr();
    gpt();
    mount();
    concurrency();
    std::cout << "5 test groups passed\n";
}

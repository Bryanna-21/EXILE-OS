#include <algorithm>
#include <cstring>
#include <exile/storage/storage_manager.hpp>
#include <limits>
#include <new>
namespace exile::storage {
char const* error_name(Error e) noexcept
{
    switch (e) {
    case Error::ok:
        return "ok";
    case Error::invalid_argument:
        return "invalid_argument";
    case Error::invalid_device:
        return "invalid_device";
    case Error::duplicate:
        return "duplicate";
    case Error::not_found:
        return "not_found";
    case Error::unavailable:
        return "unavailable";
    case Error::read_only:
        return "read_only";
    case Error::out_of_range:
        return "out_of_range";
    case Error::overflow:
        return "overflow";
    case Error::buffer_size:
        return "buffer_size";
    case Error::io:
        return "io";
    case Error::malformed:
        return "malformed";
    case Error::checksum:
        return "checksum";
    case Error::overlap:
        return "overlap";
    case Error::unsupported:
        return "unsupported";
    case Error::busy:
        return "busy";
    case Error::already_mounted:
        return "already_mounted";
    case Error::not_mounted:
        return "not_mounted";
    case Error::probe_failed:
        return "probe_failed";
    }
    return "unknown";
}
namespace {
bool valid(DeviceInfo const& i) { return !i.name.empty() && i.block_size >= 512 && i.block_size <= 65536 && (i.block_size & (i.block_size - 1)) == 0 && i.block_count && i.block_count <= UINT64_MAX / i.block_size; }
uint32_t u32(uint8_t const* p) { return uint32_t(p[0]) | (uint32_t(p[1]) << 8) | (uint32_t(p[2]) << 16) | (uint32_t(p[3]) << 24); }
uint64_t u64(uint8_t const* p) { return uint64_t(u32(p)) | (uint64_t(u32(p + 4)) << 32); }
bool zero(uint8_t const* p)
{
    for (int i = 0; i < 16; i++)
        if (p[i])
            return false;
    return true;
}
}
Error DeviceRegistry::register_device(std::shared_ptr<BlockDevice> d, DeviceId& o)
{
    if (!d)
        return Error::invalid_argument;
    auto i = d->info();
    if (!valid(i))
        return Error::invalid_argument;
    std::lock_guard l(mutex_);
    for (auto& x : records_)
        if (x.second->info.name == i.name)
            return Error::duplicate;
    if (next_ == 0)
        return Error::overflow;
    uint32_t s = next_;
    next_ = (next_ == UINT32_MAX) ? 0 : next_ + 1;
    auto r = std::make_shared<Record>();
    r->id = { s, 1 };
    r->dev = std::move(d);
    r->info = std::move(i);
    records_[s] = r;
    o = r->id;
    return Error::ok;
}
Error DeviceRegistry::unregister_device(DeviceId id)
{
    std::lock_guard l(mutex_);
    auto i = records_.find(id.slot);
    if (i == records_.end() || !(i->second->id == id))
        return Error::not_found;
    if (i->second->active || i->second->mount_refs)
        return Error::busy;
    i->second->online = false;
    records_.erase(i);
    return Error::ok;
}
Error DeviceRegistry::pin_mount(DeviceId id)
{
    std::lock_guard l(mutex_);
    auto i = records_.find(id.slot);
    if (i == records_.end() || !(i->second->id == id))
        return Error::not_found;
    if (i->second->mount_refs == SIZE_MAX)
        return Error::overflow;
    ++i->second->mount_refs;
    return Error::ok;
}
Error DeviceRegistry::unpin_mount(DeviceId id)
{
    std::lock_guard l(mutex_);
    auto i = records_.find(id.slot);
    if (i == records_.end() || !(i->second->id == id))
        return Error::not_found;
    if (!i->second->mount_refs)
        return Error::invalid_argument;
    --i->second->mount_refs;
    return Error::ok;
}
Error DeviceRegistry::inspect(DeviceId id, DeviceSnapshot& o) const
{
    std::lock_guard l(mutex_);
    auto i = records_.find(id.slot);
    if (i == records_.end() || !(i->second->id == id))
        return Error::not_found;
    o = { i->second->id, i->second->info, i->second->online, i->second->active };
    return Error::ok;
}
Error DeviceRegistry::read(DeviceId id, Request q, uint8_t* p, size_t n)
{
    std::shared_ptr<Record> r;
    {
        std::lock_guard l(mutex_);
        auto i = records_.find(id.slot);
        if (i == records_.end() || !(i->second->id == id))
            return Error::not_found;
        r = i->second;
        ++r->active;
    }
    struct G {
        DeviceRegistry* self;
        std::shared_ptr<Record> r;
        ~G()
        {
            std::lock_guard l(self->mutex_);
            --r->active;
        }
    } g { this, r };
    if (!q.blocks)
        return Error::invalid_argument;
    if (q.lba > UINT64_MAX - q.blocks)
        return Error::overflow;
    if (q.lba + q.blocks > r->info.block_count)
        return Error::out_of_range;
    if (q.blocks > SIZE_MAX / r->info.block_size)
        return Error::overflow;
    if (n != size_t(q.blocks) * r->info.block_size || (!p && n))
        return Error::buffer_size;
    std::lock_guard io(r->io);
    return r->dev->read(q, p, n);
}
Error DeviceRegistry::write(DeviceId id, Request q, uint8_t const* p, size_t n)
{
    std::shared_ptr<Record> r;
    {
        std::lock_guard l(mutex_);
        auto i = records_.find(id.slot);
        if (i == records_.end() || !(i->second->id == id))
            return Error::not_found;
        r = i->second;
        ++r->active;
    }
    struct G {
        DeviceRegistry* self;
        std::shared_ptr<Record> r;
        ~G()
        {
            std::lock_guard l(self->mutex_);
            --r->active;
        }
    } g { this, r };
    if (r->info.read_only)
        return Error::read_only;
    if (!q.blocks)
        return Error::invalid_argument;
    if (q.lba > UINT64_MAX - q.blocks)
        return Error::overflow;
    if (q.lba + q.blocks > r->info.block_count)
        return Error::out_of_range;
    if (q.blocks > SIZE_MAX / r->info.block_size)
        return Error::overflow;
    if (n != size_t(q.blocks) * r->info.block_size || (!p && n))
        return Error::buffer_size;
    std::lock_guard io(r->io);
    return r->dev->write(q, p, n);
}
std::vector<DeviceSnapshot> DeviceRegistry::list() const
{
    std::lock_guard l(mutex_);
    std::vector<DeviceSnapshot> v;
    for (auto& x : records_)
        v.push_back({ x.second->id, x.second->info, x.second->online, x.second->active });
    return v;
}
uint32_t PartitionManager::crc32(uint8_t const* p, size_t n)
{
    uint32_t c = ~0u;
    for (size_t i = 0; i < n; i++) {
        c ^= p[i];
        for (int b = 0; b < 8; b++)
            c = (c >> 1) ^ ((c & 1) ? 0xedb88320u : 0);
    }
    return ~c;
}
Error PartitionManager::scan(DeviceId id, PartitionScan& o)
{
    DeviceSnapshot d;
    auto e = r_.inspect(id, d);
    if (e != Error::ok)
        return e;
    o = {};
    std::vector<uint8_t> m(d.info.block_size);
    if ((e = r_.read(id, { 0, 1 }, m.data(), m.size())) != Error::ok)
        return e;
    if (m[510] != 0x55 || m[511] != 0xaa)
        return Error::malformed;
    bool protective = false;
    std::vector<Partition> parts;
    for (int i = 0; i < 4; i++) {
        auto* p = m.data() + 446 + i * 16;
        uint8_t t = p[4];
        uint32_t s = u32(p + 8), n = u32(p + 12);
        if (!t && !n)
            continue;
        if (!t || !n)
            return Error::malformed;
        if (t == 0xee) {
            protective = true;
            continue;
        }
        if (!s || uint64_t(s) + n > d.info.block_count)
            return Error::out_of_range;
        Partition x;
        x.device = id;
        x.first_lba = s;
        x.block_count = n;
        x.mbr_type = t;
        x.read_only = d.info.read_only;
        parts.push_back(x);
    }
    auto overlap = [](std::vector<Partition> const& v) {for(size_t i=0;i<v.size();i++)for(size_t j=i+1;j<v.size();j++)if(v[i].first_lba<v[j].first_lba+v[j].block_count&&v[j].first_lba<v[i].first_lba+v[i].block_count)return true;return false; };
    if (overlap(parts))
        return Error::overlap;
    if (!protective) {
        o.table = PartitionTable::mbr;
        o.partitions = std::move(parts);
        return Error::ok;
    }
    std::vector<uint8_t> h(d.info.block_size);
    if ((e = r_.read(id, { 1, 1 }, h.data(), h.size())) != Error::ok)
        return e;
    if (memcmp(h.data(), "EFI PART", 8))
        return Error::malformed;
    uint32_t hs = u32(h.data() + 12);
    if (hs < 92 || hs > d.info.block_size)
        return Error::malformed;
    uint32_t hc = u32(h.data() + 16);
    auto copy = std::vector<uint8_t>(h.begin(), h.begin() + hs);
    std::fill(copy.begin() + 16, copy.begin() + 20, 0);
    if (crc32(copy.data(), copy.size()) != hc)
        return Error::checksum;
    uint64_t current = u64(h.data() + 24), backup = u64(h.data() + 32), first = u64(h.data() + 40), last = u64(h.data() + 48), elba = u64(h.data() + 72);
    uint32_t count = u32(h.data() + 80), esz = u32(h.data() + 84), ec = u32(h.data() + 88);
    if (current != 1 || backup >= d.info.block_count || first > last || last >= d.info.block_count || !count || count > 16384 || esz < 128 || esz > 4096 || esz % 8)
        return Error::malformed;
    uint64_t bytes = uint64_t(count) * esz;
    if (bytes > 16 * 1024 * 1024 || elba >= d.info.block_count)
        return Error::malformed;
    uint64_t blocks = (bytes + d.info.block_size - 1) / d.info.block_size;
    if (blocks > d.info.block_count - elba)
        return Error::out_of_range;
    std::vector<uint8_t> tab(size_t(blocks) * d.info.block_size);
    if ((e = r_.read(id, { elba, uint32_t(blocks) }, tab.data(), tab.size())) != Error::ok)
        return e;
    if (crc32(tab.data(), size_t(bytes)) != ec)
        return Error::checksum;
    for (uint32_t i = 0; i < count; i++) {
        auto* p = tab.data() + size_t(i) * esz;
        if (zero(p))
            continue;
        uint64_t s = u64(p + 32), z = u64(p + 40);
        if (s > z || s < first || z > last)
            return Error::out_of_range;
        Partition x;
        x.device = id;
        x.first_lba = s;
        x.block_count = z - s + 1;
        x.read_only = d.info.read_only;
        std::copy(p, p + 16, x.type_guid.begin());
        std::copy(p + 16, p + 32, x.unique_guid.begin());
        parts.push_back(x);
    }
    if (overlap(parts))
        return Error::overlap;
    o.table = PartitionTable::gpt;
    o.partitions = std::move(parts);
    return Error::ok;
}
Error FilesystemRegistry::register_driver(std::shared_ptr<FilesystemDriver> d)
{
    if (!d || d->type().empty())
        return Error::invalid_argument;
    std::lock_guard l(mutex_);
    if (drivers_.count(std::string(d->type())))
        return Error::duplicate;
    drivers_.emplace(std::string(d->type()), std::move(d));
    return Error::ok;
}
std::shared_ptr<FilesystemDriver> FilesystemRegistry::identify(DeviceId id, Partition const& p, DeviceRegistry& r, Error& e) const
{
    std::vector<std::shared_ptr<FilesystemDriver>> candidates;
    {
        std::lock_guard l(mutex_);
        candidates.reserve(drivers_.size());
        for (auto const& entry : drivers_)
            candidates.push_back(entry.second);
    }

    std::shared_ptr<FilesystemDriver> best;
    int best_score = 0;
    for (auto const& candidate : candidates) {
        int score = candidate->probe(id, p, r);
        if (score < 0 || score > 100) {
            e = Error::probe_failed;
            return {};
        }
        if (score > best_score) {
            best_score = score;
            best = candidate;
        }
    }
    e = best ? Error::ok : Error::unsupported;
    return best;
}
std::vector<std::string> FilesystemRegistry::types() const
{
    std::lock_guard l(mutex_);
    std::vector<std::string> v;
    for (auto& x : drivers_)
        v.push_back(x.first);
    return v;
}
StorageManager::StorageManager(DeviceRegistry& d, PartitionManager& p, FilesystemRegistry& f, VfsMountApi& v)
    : devices_(d)
    , partitions_(p)
    , filesystems_(f)
    , vfs_(v)
{
}
Error StorageManager::mount(DeviceId id, Partition const& p, std::string target, bool ro)
{
    std::lock_guard operation(operation_mutex_);
    if (target.empty() || target[0] != '/')
        return Error::invalid_argument;

    DeviceSnapshot snapshot;
    auto error = devices_.inspect(id, snapshot);
    if (error != Error::ok)
        return error;
    if (!(p.device == id) || !p.block_count || p.first_lba >= snapshot.info.block_count
        || p.block_count > snapshot.info.block_count - p.first_lba)
        return Error::out_of_range;

    PartitionScan discovered;
    error = partitions_.scan(id, discovered);
    if (error != Error::ok)
        return error;
    bool verified = false;
    for (auto const& candidate : discovered.partitions) {
        if (candidate.first_lba == p.first_lba && candidate.block_count == p.block_count
            && candidate.mbr_type == p.mbr_type && candidate.type_guid == p.type_guid
            && candidate.unique_guid == p.unique_guid) {
            verified = true;
            break;
        }
    }
    if (!verified)
        return Error::invalid_argument;
    {
        std::lock_guard lock(mutex_);
        if (mounts_.count(target))
            return Error::already_mounted;
    }

    // Pin the device at the registry boundary. Direct unregister_device calls are
    // rejected until the matching successful unmount releases this lease.
    error = devices_.pin_mount(id);
    if (error != Error::ok)
        return error;
    bool retain_pin = false;
    struct MountPinGuard {
        DeviceRegistry& registry;
        DeviceId id;
        bool& retain;
        ~MountPinGuard()
        {
            if (!retain)
                (void)registry.unpin_mount(id);
        }
    } pin_guard { devices_, id, retain_pin };

    Error identify_error;
    std::shared_ptr<FilesystemDriver> driver;
    try {
        driver = filesystems_.identify(id, p, devices_, identify_error);
    } catch (...) {
        return Error::io;
    }
    if (!driver)
        return identify_error;
    std::shared_ptr<FilesystemInstance> instance;
    try {
        error = driver->mount(id, p, devices_, instance);
    } catch (...) {
        return Error::io;
    }
    if (error != Error::ok)
        return error;
    if (!instance)
        return Error::probe_failed;
    if (instance->type() != driver->type())
        return Error::invalid_argument;

    bool effective_read_only = ro || snapshot.info.read_only || p.read_only;
    try {
        auto filesystem_type = std::string(driver->type());
        // Publish both ownership records before asking VFS to commit the mount.
        // The manager lock hides this provisional state from mounted() and
        // prevents remove/unmount observers from seeing a half-committed volume.
        std::lock_guard lock(mutex_);
        auto [mount_it, mount_inserted] = mounts_.emplace(
            target, MountedVolume { id, p, target, filesystem_type, effective_read_only });
        if (!mount_inserted)
            return Error::already_mounted;
        try {
            auto [instance_it, instance_inserted] = instances_.emplace(target, instance);
            (void)instance_it;
            if (!instance_inserted) {
                mounts_.erase(mount_it);
                return Error::already_mounted;
            }
        } catch (...) {
            mounts_.erase(mount_it);
            throw;
        }

        try {
            error = vfs_.mount(target, instance, effective_read_only);
        } catch (...) {
            instances_.erase(target);
            mounts_.erase(mount_it);
            return Error::io;
        }
        if (error != Error::ok) {
            instances_.erase(target);
            mounts_.erase(mount_it);
            return error;
        }
        retain_pin = true;
    } catch (std::bad_alloc const&) {
        return Error::unavailable;
    } catch (...) {
        return Error::io;
    }
    return Error::ok;
}
Error StorageManager::unmount(std::string_view target)
{
    std::lock_guard operation(operation_mutex_);
    std::lock_guard lock(mutex_);
    auto it = mounts_.find(target);
    if (it == mounts_.end())
        return Error::not_mounted;
    Error error;
    try {
        error = vfs_.unmount(target);
    } catch (...) {
        return Error::io;
    }
    if (error != Error::ok)
        return error; // preserve instance and device pin if VFS still has users
    auto device = it->second.device;
    instances_.erase(it->first);
    mounts_.erase(it);
    (void)devices_.unpin_mount(device);
    return Error::ok;
}
Error StorageManager::remove_device(DeviceId id)
{
    std::lock_guard operation(operation_mutex_);
    std::lock_guard l(mutex_);
    for (auto& x : mounts_)
        if (x.second.device == id)
            return Error::busy;
    return devices_.unregister_device(id);
}
std::vector<MountedVolume> StorageManager::mounted() const
{
    std::lock_guard l(mutex_);
    std::vector<MountedVolume> v;
    for (auto& x : mounts_)
        v.push_back(x.second);
    return v;
}
Error PartitionDevice::read(uint64_t l, uint32_t n, uint8_t* p, size_t z)
{
    if (!n)
        return Error::invalid_argument;
    if (l > p_.block_count || n > p_.block_count - l)
        return Error::out_of_range;
    if (p_.first_lba > UINT64_MAX - l)
        return Error::overflow;
    return r_.read(p_.device, { p_.first_lba + l, n }, p, z);
}
Error PartitionDevice::write(uint64_t l, uint32_t n, uint8_t const* p, size_t z)
{
    if (p_.read_only)
        return Error::read_only;
    if (!n)
        return Error::invalid_argument;
    if (l > p_.block_count || n > p_.block_count - l)
        return Error::out_of_range;
    if (p_.first_lba > UINT64_MAX - l)
        return Error::overflow;
    return r_.write(p_.device, { p_.first_lba + l, n }, p, z);
}
}

#include <exile/storage/vfs_mount_adapter.hpp>
#include <new>

namespace exile::storage {
namespace {
std::shared_ptr<exile::vfs::Filesystem> no_filesystem_factory() noexcept
{
    return {};
}
} // namespace
Error from_vfs_error(exile::vfs::Error error) noexcept
{
    using V = exile::vfs::Error;
    switch (error) {
    case V::ok:
        return Error::ok;
    case V::invalid_argument:
    case V::invalid_path:
    case V::name_too_long:
    case V::path_too_long:
    case V::not_directory:
    case V::is_directory:
    case V::bad_access:
    case V::invalid_handle:
    case V::stale_handle:
        return Error::invalid_argument;
    case V::not_found:
        return Error::not_found;
    case V::exists:
        return Error::already_mounted;
    case V::permission_denied:
        return Error::unavailable;
    case V::read_only:
        return Error::read_only;
    case V::not_empty:
    case V::busy:
        return Error::busy;
    case V::unsupported:
        return Error::unsupported;
    case V::no_space:
        return Error::unavailable;
    case V::io:
        return Error::io;
    case V::loop:
        return Error::invalid_argument;
    }
    return Error::io;
}
VfsMountAdapter::VfsMountAdapter(exile::vfs::Vfs& vfs, exile::vfs::Credentials credentials)
    : vfs_(vfs)
    , credentials_(credentials)
{
}
Error VfsMountAdapter::register_filesystem_type(std::string_view type)
{
    if (type.empty())
        return Error::invalid_argument;
    try {
        // Register a sentinel factory for this type. ESM supplies the actual
        // volume-specific Filesystem instance to Vfs::mount; mount_new receives
        // nullptr and is therefore not a supported construction path.
        auto result = vfs_.register_type(std::string(type), no_filesystem_factory);
        return result == exile::vfs::Error::exists ? Error::ok : from_vfs_error(result);
    } catch (std::bad_alloc const&) {
        return Error::unavailable;
    } catch (...) {
        return Error::io;
    }
}
Error VfsMountAdapter::mount(std::string_view target, std::shared_ptr<FilesystemInstance> instance, bool read_only)
{
    if (target.empty() || !instance || instance->type().empty())
        return Error::invalid_argument;
    auto vfs_instance = std::dynamic_pointer_cast<VfsFilesystemInstance>(instance);
    if (!vfs_instance)
        return Error::unsupported;
    auto filesystem = vfs_instance->vfs_filesystem();
    if (!filesystem)
        return Error::unsupported;
    if (filesystem->type() != instance->type())
        return Error::invalid_argument;

    std::lock_guard lock(mutex_);
    if (mounts_.find(target) != mounts_.end())
        return Error::already_mounted;
    decltype(mounts_)::iterator inserted_it = mounts_.end();
    try {
        std::string key(target);
        auto [it, inserted] = mounts_.emplace(key, instance);
        if (!inserted)
            return Error::already_mounted;
        inserted_it = it;
        std::string type(filesystem->type());
        auto result = vfs_.mount(target, type, std::move(filesystem),
            exile::vfs::MountOptions { read_only, false, true }, credentials_);
        if (result != exile::vfs::Error::ok) {
            mounts_.erase(it);
            return from_vfs_error(result);
        }
    } catch (std::bad_alloc const&) {
        if (inserted_it != mounts_.end())
            mounts_.erase(inserted_it);
        return Error::unavailable;
    } catch (...) {
        if (inserted_it != mounts_.end())
            mounts_.erase(inserted_it);
        return Error::io;
    }
    return Error::ok;
}
Error VfsMountAdapter::unmount(std::string_view target)
{
    std::lock_guard lock(mutex_);
    auto it = mounts_.find(target);
    if (it == mounts_.end())
        return Error::not_mounted;
    auto result = vfs_.unmount(target, credentials_);
    if (result != exile::vfs::Error::ok)
        return from_vfs_error(result);
    mounts_.erase(it);
    return Error::ok;
}
std::size_t VfsMountAdapter::mounted_count() const
{
    std::lock_guard lock(mutex_);
    return mounts_.size();
}
} // namespace exile::storage

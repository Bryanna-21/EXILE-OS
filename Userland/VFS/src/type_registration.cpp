#include <exile/vfs/vfs.hpp>
#include <utility>

namespace exile::vfs {

Error Vfs::register_type(std::string type)
{
    if (type.empty())
        return Error::invalid_path;
    std::lock_guard lock(mutex_);
    if (types_.find(type) != types_.end())
        return Error::exists;
    // Empty factory means only an explicitly supplied Filesystem can be mounted.
    // Vfs::mount_new currently reports the unavailable factory as Error::io.
    types_.emplace(std::move(type), std::function<std::shared_ptr<Filesystem>()>{});
    return Error::ok;
}

} // namespace exile::vfs

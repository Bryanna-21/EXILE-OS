#pragma once
#include <exile/storage/storage_manager.hpp>
#include <exile/vfs/vfs.hpp>
#include <map>
#include <mutex>
#include <string>

namespace exile::storage {

class VfsFilesystemInstance : public FilesystemInstance {
public:
    virtual std::shared_ptr<exile::vfs::Filesystem> vfs_filesystem() const noexcept = 0;
};
class VfsMountAdapter final : public VfsMountApi {
public:
    explicit VfsMountAdapter(exile::vfs::Vfs&, exile::vfs::Credentials = { 0, 0, true });
    Error register_filesystem_type(std::string_view type);
    Error mount(std::string_view target, std::shared_ptr<FilesystemInstance>, bool read_only) override;
    Error unmount(std::string_view target) override;
    std::size_t mounted_count() const;

private:
    exile::vfs::Vfs& vfs_;
    exile::vfs::Credentials credentials_;
    mutable std::mutex mutex_;
    std::map<std::string, std::shared_ptr<FilesystemInstance>, std::less<>> mounts_;
};
Error from_vfs_error(exile::vfs::Error) noexcept;
} // namespace exile::storage

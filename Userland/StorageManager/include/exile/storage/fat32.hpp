#pragma once

#include <exile/storage/storage_manager.hpp>
#include <exile/storage/vfs_mount_adapter.hpp>

namespace exile::storage::fat32 {

class Driver final : public FilesystemDriver {
public:
    std::string_view type() const noexcept override { return "fat32"; }
    int probe(DeviceId, Partition const&, DeviceRegistry&) override;
    Error mount(DeviceId, Partition const&, DeviceRegistry&, std::shared_ptr<FilesystemInstance>&) override;
};

} // namespace exile::storage::fat32

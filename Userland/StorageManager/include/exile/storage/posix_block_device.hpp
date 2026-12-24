#pragma once

#include <exile/storage/storage_manager.hpp>
#include <memory>
#include <string>

namespace exile::storage {

// POSIX-backed block-device adapter. Geometry and identity must come from a
// trusted device-discovery layer; this class only owns and performs bounded I/O.
class PosixBlockDevice final : public BlockDevice {
public:
    static Error open(std::string const& path, DeviceInfo info, std::shared_ptr<PosixBlockDevice>& output);

    ~PosixBlockDevice() override;
    PosixBlockDevice(PosixBlockDevice const&) = delete;
    PosixBlockDevice& operator=(PosixBlockDevice const&) = delete;

    DeviceInfo info() const override;
    Error read(Request, uint8_t*, size_t) override;
    Error write(Request, uint8_t const*, size_t) override;

private:
    PosixBlockDevice(int fd, DeviceInfo info);
    Error transfer(bool write, Request, void*, size_t);

    int fd_ { -1 };
    DeviceInfo info_;
};

} // namespace exile::storage

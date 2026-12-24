#include <cerrno>
#include <exile/storage/posix_block_device.hpp>
#include <fcntl.h>
#include <limits>
#include <new>
#include <sys/stat.h>
#include <unistd.h>

namespace exile::storage {

namespace {
bool valid_info(DeviceInfo const& info)
{
    return !info.name.empty()
        && info.block_size >= 512
        && info.block_size <= 65536
        && (info.block_size & (info.block_size - 1)) == 0
        && info.block_count != 0
        && info.block_count <= UINT64_MAX / info.block_size;
}
}

PosixBlockDevice::PosixBlockDevice(int fd, DeviceInfo info)
    : fd_(fd)
    , info_(std::move(info))
{
}

PosixBlockDevice::~PosixBlockDevice()
{
    if (fd_ >= 0)
        (void)::close(fd_);
}

Error PosixBlockDevice::open(std::string const& path, DeviceInfo info, std::shared_ptr<PosixBlockDevice>& output)
{
    if (path.empty() || !valid_info(info))
        return Error::invalid_argument;

    int flags = (info.read_only ? O_RDONLY : O_RDWR);
#ifdef O_CLOEXEC
    flags |= O_CLOEXEC;
#endif
#ifdef O_NOFOLLOW
    flags |= O_NOFOLLOW;
#endif
    int fd;
    do {
        fd = ::open(path.c_str(), flags);
    } while (fd < 0 && errno == EINTR);
    if (fd < 0)
        return errno == ENOENT ? Error::not_found : Error::io;

    struct stat status{};
    if (::fstat(fd, &status) < 0) {
        (void)::close(fd);
        return Error::io;
    }

    if (!S_ISREG(status.st_mode) && !S_ISBLK(status.st_mode)) {
        (void)::close(fd);
        return Error::invalid_argument;
    }

    // Regular image files have an observable size. For block devices, capacity
    // remains supplied by the trusted discovery layer, not guessed from st_size.
    if (S_ISREG(status.st_mode)) {
        auto required_bytes = info.block_count * info.block_size;
        if (status.st_size < 0 || static_cast<uint64_t>(status.st_size) < required_bytes) {
            (void)::close(fd);
            return Error::out_of_range;
        }
    }

    auto* instance = new (std::nothrow) PosixBlockDevice(fd, std::move(info));
    if (!instance) {
        (void)::close(fd);
        return Error::unavailable;
    }
    try {
        output = std::shared_ptr<PosixBlockDevice>(instance);
    } catch (std::bad_alloc const&) {
        // shared_ptr deletes instance if control-block allocation fails.
        return Error::unavailable;
    }
    return Error::ok;
}

#if defined(__GNUC__) && !defined(__clang__)
#  pragma GCC diagnostic push
#  pragma GCC diagnostic ignored "-Wanalyzer-use-of-uninitialized-value"
#endif
DeviceInfo PosixBlockDevice::info() const
{
    return DeviceInfo {
        std::string(info_.name.data(), info_.name.size()),
        info_.block_size,
        info_.block_count,
        info_.read_only,
        info_.removable
    };
}
#if defined(__GNUC__) && !defined(__clang__)
#  pragma GCC diagnostic pop
#endif
Error PosixBlockDevice::read(Request request, uint8_t* output, size_t size)
{
    return transfer(false, request, output, size);
}

Error PosixBlockDevice::write(Request request, uint8_t const* input, size_t size)
{
    if (info_.read_only)
        return Error::read_only;
    return transfer(true, request, const_cast<uint8_t*>(input), size);
}

Error PosixBlockDevice::transfer(bool writing, Request request, void* buffer, size_t size)
{
    if (request.blocks == 0 || (!buffer && size != 0))
        return Error::invalid_argument;
    if (request.lba > info_.block_count || request.blocks > info_.block_count - request.lba)
        return Error::out_of_range;
    if (request.blocks > SIZE_MAX / info_.block_size)
        return Error::overflow;

    auto expected_size = static_cast<size_t>(request.blocks) * info_.block_size;
    if (size != expected_size)
        return Error::buffer_size;

    auto offset = request.lba * info_.block_size;
    if (offset > static_cast<uint64_t>(std::numeric_limits<off_t>::max())
        || size > static_cast<uint64_t>(std::numeric_limits<off_t>::max()) - offset)
        return Error::overflow;

    auto* bytes = static_cast<uint8_t*>(buffer);
    size_t completed = 0;
    while (completed < size) {
        auto current_offset = static_cast<off_t>(offset + completed);
        ssize_t result;
        if (writing) {
            result = ::pwrite(fd_, bytes + completed, size - completed, current_offset);
        } else {
            result = ::pread(fd_, bytes + completed, size - completed, current_offset);
        }
        if (result < 0 && errno == EINTR)
            continue;
        if (result <= 0)
            return Error::io;
        completed += static_cast<size_t>(result);
    }
    return Error::ok;
}

} // namespace exile::storage

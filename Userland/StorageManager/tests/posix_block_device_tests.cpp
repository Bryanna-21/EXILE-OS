#include <exile/storage/posix_block_device.hpp>

#include <array>
#include <cassert>
#include <cerrno>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fcntl.h>
#include <iostream>
#include <string>
#include <unistd.h>
#include <vector>

using namespace exile::storage;

static std::string make_image(size_t bytes)
{
    char path[] = "/tmp/exile-posix-block-XXXXXX";
    int fd = ::mkstemp(path);
    assert(fd >= 0);
    std::vector<uint8_t> contents(bytes, 0);
    for (size_t i = 0; i < contents.size(); ++i)
        contents[i] = static_cast<uint8_t>(i & 0xff);
    size_t written = 0;
    while (written < contents.size()) {
        auto result = ::write(fd, contents.data() + written, contents.size() - written);
        assert(result > 0);
        written += static_cast<size_t>(result);
    }
    assert(::close(fd) == 0);
    return path;
}

int main()
{
    auto path = make_image(8 * 512);
    DeviceInfo info { "test-image", 512, 8, false, false };
    std::shared_ptr<PosixBlockDevice> device;
    assert(PosixBlockDevice::open(path, info, device) == Error::ok);
    assert(device);

    std::array<uint8_t, 512> sector {};
    assert(device->read({ 1, 1 }, sector.data(), sector.size()) == Error::ok);
    assert(sector[0] == 0);
    assert(sector[1] == 1);
    assert(sector[255] == 255);

    std::array<uint8_t, 512> replacement {};
    replacement.fill(0xa5);
    assert(device->write({ 2, 1 }, replacement.data(), replacement.size()) == Error::ok);
    sector.fill(0);
    assert(device->read({ 2, 1 }, sector.data(), sector.size()) == Error::ok);
    assert(sector == replacement);

    assert(device->read({ 8, 1 }, sector.data(), sector.size()) == Error::out_of_range);
    assert(device->read({ 0, 1 }, sector.data(), 1) == Error::buffer_size);
    assert(device->read({ 0, 0 }, sector.data(), 0) == Error::invalid_argument);

    device.reset();
    info.read_only = true;
    assert(PosixBlockDevice::open(path, info, device) == Error::ok);
    assert(device->write({ 0, 1 }, replacement.data(), replacement.size()) == Error::read_only);
    device.reset();

    DeviceInfo too_large { "truncated", 512, 9, true, false };
    assert(PosixBlockDevice::open(path, too_large, device) == Error::out_of_range);

    DeviceInfo invalid { "", 512, 8, true, false };
    assert(PosixBlockDevice::open(path, invalid, device) == Error::invalid_argument);
    assert(PosixBlockDevice::open("/definitely/not/an/exile-device", info, device) == Error::not_found);

    assert(::unlink(path.c_str()) == 0);
    std::cout << "POSIX block-device adapter tests passed\n";
    return 0;
}

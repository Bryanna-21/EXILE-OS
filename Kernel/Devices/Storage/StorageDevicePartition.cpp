/*
 * Copyright (c) 2018-2020, Andreas Kling <kling@serenityos.org>
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#include <Kernel/API/MajorNumberAllocation.h>
#include <Kernel/Debug.h>
#include <Kernel/Devices/Device.h>
#include <Kernel/Devices/Storage/StorageDevice.h>
#include <Kernel/Devices/Storage/StorageDevicePartition.h>
#include <Kernel/FileSystem/OpenFileDescription.h>

namespace Kernel {

ErrorOr<NonnullRefPtr<StorageDevicePartition>> StorageDevicePartition::create(StorageDevice& device, MinorNumber minor_number, Partition::DiskPartitionMetadata metadata)
{
    if (metadata.end_block() < metadata.start_block() || metadata.end_block() >= device.max_mathematical_addressable_block())
        return EINVAL;
    auto partition_block_count = metadata.end_block() - metadata.start_block() + 1;
    if (partition_block_count > static_cast<u64>(~static_cast<size_t>(0)) / device.block_size())
        return EOVERFLOW;
    return TRY(Device::try_create_device<StorageDevicePartition>(device, minor_number, metadata));
}

StorageDevicePartition::StorageDevicePartition(StorageDevice& device, MinorNumber minor_number, Partition::DiskPartitionMetadata metadata)
    : BlockDevice(MajorAllocation::BlockDeviceFamily::StoragePartition, minor_number, device.block_size())
    , m_device(device)
    , m_metadata(metadata)
{
}

StorageDevicePartition::~StorageDevicePartition() = default;

Partition::DiskPartitionMetadata const& StorageDevicePartition::metadata() const
{
    return m_metadata;
}

void StorageDevicePartition::start_request(AsyncBlockDeviceRequest& request)
{
    auto device = m_device.strong_ref();
    if (!device) {
        request.complete(AsyncBlockDeviceRequest::RequestResult::Failure);
        return;
    }
    auto partition_start = m_metadata.start_block();
    auto partition_end = m_metadata.end_block();
    if (partition_end < partition_start || partition_end == ~0ull) {
        request.complete(AsyncBlockDeviceRequest::RequestResult::Failure);
        return;
    }
    auto partition_block_count = partition_end - partition_start + 1;
    auto request_index = request.block_index();
    auto request_count = static_cast<u64>(request.block_count());
    if (request_count == 0 || request_index >= partition_block_count || request_count > partition_block_count - request_index
        || partition_start > ~0ull - request_index) {
        request.complete(AsyncBlockDeviceRequest::RequestResult::Failure);
        return;
    }
    auto absolute_block_index = partition_start + request_index;
    auto device_block_count = device->max_mathematical_addressable_block();
    if (absolute_block_index >= device_block_count || request_count > device_block_count - absolute_block_index
        || request.buffer_size() != request_count * block_size()) {
        request.complete(AsyncBlockDeviceRequest::RequestResult::Failure);
        return;
    }
    auto sub_request_or_error = device->try_make_request<AsyncBlockDeviceRequest>(request.request_type(),
        absolute_block_index, request.block_count(), request.buffer(), request.buffer_size());
    if (sub_request_or_error.is_error()) {
        request.complete(AsyncBlockDeviceRequest::RequestResult::Failure);
        return;
    }
    request.add_sub_request(sub_request_or_error.release_value());
}

ErrorOr<size_t> StorageDevicePartition::read(OpenFileDescription& fd, u64 offset, UserOrKernelBuffer& outbuf, size_t len)
{
    auto device = m_device.strong_ref();
    if (!device)
        return Error::from_errno(EIO);

    size_t total_block_count = m_metadata.end_block() - m_metadata.start_block() + 1;

    // NOTE: The last available offset is actually just after the last addressable block.
    if (offset >= total_block_count * block_size())
        return 0;
    size_t nread = min(static_cast<size_t>(total_block_count * block_size() - offset), len);
    u64 adjust = m_metadata.start_block() * block_size();
    dbgln_if(OFFD_DEBUG, "StorageDevicePartition::read offset={}, adjust={}, len={}", fd.offset(), adjust, nread);
    return device->read(fd, offset + adjust, outbuf, nread);
}

ErrorOr<size_t> StorageDevicePartition::write(OpenFileDescription& fd, u64 offset, UserOrKernelBuffer const& inbuf, size_t len)
{
    auto device = m_device.strong_ref();
    if (!device)
        return Error::from_errno(EIO);

    size_t total_block_count = m_metadata.end_block() - m_metadata.start_block() + 1;

    // NOTE: The last available offset is actually just after the last addressable block.
    if (offset >= total_block_count * block_size())
        return Error::from_errno(ENOSPC);
    size_t nwrite = min(static_cast<size_t>(total_block_count * block_size() - offset), len);
    u64 adjust = m_metadata.start_block() * block_size();
    dbgln_if(OFFD_DEBUG, "StorageDevicePartition::write offset={}, adjust={}, len={}", offset, adjust, nwrite);
    return device->write(fd, offset + adjust, inbuf, nwrite);
}

StringView StorageDevicePartition::class_name() const
{
    return "StorageDevicePartition"sv;
}

}

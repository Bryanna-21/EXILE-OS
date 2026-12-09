/*
 * Copyright (c) 2021, Pankaj R <pankydev8@gmail.com>
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#include <AK/NonnullOwnPtr.h>
#include <Kernel/Devices/Device.h>
#include <Kernel/Devices/Storage/NVMe/NVMeController.h>
#include <Kernel/Devices/Storage/NVMe/NVMeNameSpace.h>
#include <Kernel/Memory/MemoryManager.h>
#include <Kernel/Devices/Storage/StorageManagement.h>

namespace Kernel {

UNMAP_AFTER_INIT ErrorOr<NonnullRefPtr<NVMeNameSpace>> NVMeNameSpace::create(NVMeController const& controller, Vector<NonnullLockRefPtr<NVMeQueue>> queues, u16 nsid, u64 max_addressable_block, size_t lba_size)
{
    auto device = TRY(Device::try_create_device<NVMeNameSpace>(StorageDevice::LUNAddress { controller.controller_id(), nsid, 0 }, controller.hardware_relative_controller_id(), move(queues), max_addressable_block, lba_size, nsid));
    return device;
}

UNMAP_AFTER_INIT NVMeNameSpace::NVMeNameSpace(LUNAddress logical_unit_number_address, u32 hardware_relative_controller_id, Vector<NonnullLockRefPtr<NVMeQueue>> queues, size_t max_addresable_block, size_t lba_size, u16 nsid)
    : StorageDevice(logical_unit_number_address, hardware_relative_controller_id, lba_size, max_addresable_block)
    , m_nsid(nsid)
    , m_queues(move(queues))
{
}

void NVMeNameSpace::start_request(AsyncBlockDeviceRequest& request)
{
    if (m_queues.is_empty()) {
        request.complete(AsyncDeviceRequest::OutOfMemory);
        return;
    }
    auto index = Processor::current_id() % m_queues.size();
    auto& queue = m_queues.at(index);

    // Each in-flight command owns its own DMA page. A per-CPU or per-namespace
    // shared page is still unsafe: a second request can overwrite it before the
    // controller completes the first command.
    RefPtr<Memory::PhysicalRAMPage> dma_page;
    auto dma_region_or_error = MM.allocate_dma_buffer_page("NVMe request DMA"sv, Memory::Region::Access::ReadWrite, dma_page, Memory::MemoryType::NonCacheable);
    if (dma_region_or_error.is_error() || dma_page.is_null()) {
        request.complete(AsyncDeviceRequest::OutOfMemory);
        return;
    }
    auto dma_region = dma_region_or_error.release_value();
    // This driver currently programs only PRP1, so requests must fit in the
    // single DMA page owned by the command. Reject oversized requests instead
    // of panicking or allowing the controller to DMA beyond that page.
    auto total_blocks = max_mathematical_addressable_block();
    auto request_block_index = request.block_index();
    auto request_block_count = static_cast<u64>(request.block_count());
    if (request_block_count == 0 || request_block_count > (PAGE_SIZE / block_size())
        || request.buffer_size() != request_block_count * block_size()
        || request_block_index >= total_blocks || request_block_count > total_blocks - request_block_index) {
        request.complete(AsyncDeviceRequest::Failure);
        return;
    }

    if (request.request_type() == AsyncBlockDeviceRequest::Read) {
        queue->read(request, m_nsid, request.block_index(), request.block_count(), move(dma_region));
    } else {
        queue->write(request, m_nsid, request.block_index(), request.block_count(), move(dma_region));
    }
}
}

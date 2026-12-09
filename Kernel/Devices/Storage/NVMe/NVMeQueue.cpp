/*
 * Copyright (c) 2021, Pankaj R <pankydev8@gmail.com>
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#include <AK/Time.h>
#include <Kernel/Arch/Delay.h>
#include <Kernel/Arch/MemoryFences.h>
#include <Kernel/Devices/Storage/NVMe/NVMeController.h>
#include <Kernel/Devices/Storage/NVMe/NVMeInterruptQueue.h>
#include <Kernel/Devices/Storage/NVMe/NVMePollQueue.h>
#include <Kernel/Devices/Storage/NVMe/NVMeQueue.h>
#include <Kernel/Library/StdLib.h>

namespace Kernel {
ErrorOr<NonnullLockRefPtr<NVMeQueue>> NVMeQueue::try_create(NVMeController& device, u16 qid, Optional<InterruptNumber> irq, u32 q_depth, OwnPtr<Memory::Region> cq_dma_region, OwnPtr<Memory::Region> sq_dma_region, Doorbell db_regs, QueueType queue_type)
{
    if (queue_type == QueueType::Polled) {
        auto queue = TRY(NVMePollQueue::try_create(qid, q_depth, move(cq_dma_region), move(sq_dma_region), move(db_regs)));
        if (!queue->m_requests_capacity_ready)
            return ENOMEM;
        return queue;
    }

    auto queue = TRY(NVMeInterruptQueue::try_create(device, qid, irq.release_value(), q_depth, move(cq_dma_region), move(sq_dma_region), move(db_regs)));
    if (!queue->m_requests_capacity_ready)
        return ENOMEM;
    return queue;
}

UNMAP_AFTER_INIT NVMeQueue::NVMeQueue(u16 qid, u32 q_depth, OwnPtr<Memory::Region> cq_dma_region, OwnPtr<Memory::Region> sq_dma_region, Doorbell db_regs)
    : m_qid(qid)
    , m_admin_queue(qid == 0)
    , m_qdepth(q_depth)
    , m_cq_dma_region(move(cq_dma_region))
    , m_sq_dma_region(move(sq_dma_region))
    , m_db_regs(move(db_regs))
{
    VERIFY(q_depth >= 2);
    m_requests.with([this, q_depth](auto& requests) {
        m_requests_capacity_ready = !requests.try_ensure_capacity(q_depth).is_error();
    });
    m_sqe_array = { reinterpret_cast<NVMeSubmission*>(m_sq_dma_region->vaddr().as_ptr()), m_qdepth };
    m_cqe_array = { reinterpret_cast<NVMeCompletion*>(m_cq_dma_region->vaddr().as_ptr()), m_qdepth };
}

bool NVMeQueue::cqe_available()
{
    return PHASE_TAG(m_cqe_array[m_cq_head].status) == m_cq_valid_phase;
}

void NVMeQueue::update_cqe_head()
{
    // To prevent overflow, use a temp variable
    u32 temp_cq_head = m_cq_head + 1;
    if (temp_cq_head == m_qdepth) {
        m_cq_head = 0;
        m_cq_valid_phase ^= 1;
    } else {
        m_cq_head = temp_cq_head;
    }
}

Optional<NVMeCompletionInfo> NVMeQueue::process_one_cq()
{
    SpinlockLocker lock(m_cq_lock);
    // Completion entries are written by the controller through DMA.
    full_memory_fence();
    if (!cqe_available())
        return {};

    NVMeCompletionInfo completion {
        .cmdid = m_cqe_array[m_cq_head].command_id,
        .status = CQ_STATUS_FIELD(m_cqe_array[m_cq_head].status),
        .result = m_cqe_array[m_cq_head].cmd_spec,
    };
    dbgln_if(NVME_DEBUG, "NVMe: Completion with status {:x} and command identifier {}. CQ_HEAD: {}", completion.status, completion.cmdid, m_cq_head);

    // Release the CQ entry before running callbacks. A callback can start another
    // request and re-enter the polling path on this CPU.
    update_cqe_head();
    update_cq_doorbell();
    return completion;
}

bool NVMeQueue::request_is_pending(u16 cmdid)
{
    return m_requests.with([cmdid](auto& requests) {
        return requests.contains(cmdid);
    });
}

void NVMeQueue::submit_sqe(NVMeSubmission& sub)
{
    SpinlockLocker lock(m_sq_lock);

    memcpy(&m_sqe_array[m_sq_tail], &sub, sizeof(NVMeSubmission));
    {
        u32 temp_sq_tail = m_sq_tail + 1;
        if (temp_sq_tail == m_qdepth)
            m_sq_tail = 0;
        else
            m_sq_tail = temp_sq_tail;
    }

    dbgln_if(NVME_DEBUG, "NVMe: Submission with command identifier {}. SQ_TAIL: {}", sub.cmdid, m_sq_tail);
    update_sq_doorbell();
}

void NVMeQueue::complete_current_request_impl(u16 status, u32 result, NVMeIO& request_pdu)
{
    auto current_request = request_pdu.request;
    AsyncDeviceRequest::RequestResult req_result = AsyncDeviceRequest::Success;

    ScopeGuard guard = [&req_result, status, result, &request_pdu] {
        if (request_pdu.request)
            request_pdu.request->complete(req_result);
        if (request_pdu.end_io_handler)
            request_pdu.end_io_handler(status, result);
        request_pdu.clear();
    };

    // There can be submission without any request associated with it such as with
    // admin queue commands during init. If there is no request, we are done
    if (!current_request)
        return;

    if (status) {
        req_result = AsyncBlockDeviceRequest::Failure;
        return;
    }

    if (current_request->request_type() == AsyncBlockDeviceRequest::RequestType::Read) {
        VERIFY(request_pdu.dma_region);
        if (auto result = current_request->write_to_buffer(current_request->buffer(), request_pdu.dma_region->vaddr().as_ptr(), current_request->buffer_size()); result.is_error()) {
            req_result = AsyncBlockDeviceRequest::MemoryFault;
            return;
        }
    }
}

void NVMeQueue::complete_current_request(u16 cmdid, u16 status, u32 result)
{
    Optional<NVMeIO> request_pdu;
    m_requests.with([cmdid, &request_pdu](auto& requests) {
        request_pdu = requests.take(cmdid);
    });
    if (!request_pdu.has_value()) {
        dmesgln("NVMe: Completion for command identifier {} was already retired", cmdid);
        return;
    }
    complete_current_request_impl(status, result, request_pdu.value());
}

Optional<u16> NVMeQueue::reserve_request_cid(NVMeIO request_pdu)
{
    Optional<u16> reserved_cid;
    m_requests.with([this, &request_pdu, &reserved_cid](auto& requests) {
        // Submission and completion rings reserve one entry to distinguish
        // full from empty. Never overwrite a command that is still in flight.
        if (m_qdepth < 2 || requests.size() >= m_qdepth - 1)
            return;

        for (u32 offset = 0; offset < m_qdepth; ++offset) {
            auto candidate = static_cast<u16>((m_tag + offset) % m_qdepth);
            if (requests.contains(candidate))
                continue;

            requests.set(candidate, move(request_pdu));
            m_tag = (static_cast<u32>(candidate) + 1) % m_qdepth;
            reserved_cid = candidate;
            return;
        }
    });
    return reserved_cid;
}

u16 NVMeQueue::submit_sync_sqe(NVMeSubmission& sub, u32* result_out)
{
    u16 cmd_status = 0;
    auto cid = reserve_request_cid({ nullptr, [this, &cmd_status, result_out](u16 status, u32 result) mutable {
        cmd_status = status;
        if (result_out)
            *result_out = result;
        m_sync_wait_queue.wake_all();
    }, nullptr });
    if (!cid.has_value())
        return 0xffff;
    sub.cmdid = cid.value();
    submit_sqe(sub);

    // Admin commands must not hang boot forever if a controller never completes a command.
    if (request_is_pending(sub.cmdid)) {
        auto timeout = Duration::from_seconds(5);
        (void)m_sync_wait_queue.wait_on(Thread::BlockTimeout(false, &timeout), "NVMe sync submit"sv);
    }
    if (request_is_pending(sub.cmdid)) {
        // Retire the callback before returning; it captures stack state. The controller's
        // initialization failure path disables bus mastering and resets the controller.
        m_requests.with([cmdid = sub.cmdid](auto& requests) {
            (void)requests.take(cmdid);
        });
        dmesgln("NVMe: Timed out waiting for admin command {}", sub.cmdid);
        return 0xffff;
    }
    return cmd_status;
}

void NVMeQueue::read(AsyncBlockDeviceRequest& request, u16 nsid, u64 index, u32 count, NonnullOwnPtr<Memory::Region> dma_region)
{
    NVMeSubmission sub {};
    sub.op = OP_NVME_READ;
    sub.rw.nsid = nsid;
    sub.rw.slba = AK::convert_between_host_and_little_endian(index);
    // No. of lbas is 0 based
    sub.rw.length = AK::convert_between_host_and_little_endian((count - 1) & 0xFFFF);
    sub.rw.data_ptr.prp1 = reinterpret_cast<u64>(AK::convert_between_host_and_little_endian(dma_region->physical_page(0)->paddr().as_ptr()));
    auto cid = reserve_request_cid({ request, nullptr, move(dma_region) });
    if (!cid.has_value()) {
        request.complete(AsyncDeviceRequest::OutOfMemory);
        return;
    }
    sub.cmdid = cid.value();

    full_memory_fence();
    submit_sqe(sub);
}

void NVMeQueue::write(AsyncBlockDeviceRequest& request, u16 nsid, u64 index, u32 count, NonnullOwnPtr<Memory::Region> dma_region)
{
    NVMeSubmission sub {};

    sub.op = OP_NVME_WRITE;
    sub.rw.nsid = nsid;
    sub.rw.slba = AK::convert_between_host_and_little_endian(index);
    // No. of lbas is 0 based
    sub.rw.length = AK::convert_between_host_and_little_endian((count - 1) & 0xFFFF);
    sub.rw.data_ptr.prp1 = reinterpret_cast<u64>(AK::convert_between_host_and_little_endian(dma_region->physical_page(0)->paddr().as_ptr()));
    if (auto result = request.read_from_buffer(request.buffer(), dma_region->vaddr().as_ptr(), request.buffer_size()); result.is_error()) {
        request.complete(AsyncDeviceRequest::MemoryFault);
        return;
    }

    auto cid = reserve_request_cid({ request, nullptr, move(dma_region) });
    if (!cid.has_value()) {
        request.complete(AsyncDeviceRequest::OutOfMemory);
        return;
    }
    sub.cmdid = cid.value();

    full_memory_fence();
    submit_sqe(sub);
}

UNMAP_AFTER_INIT NVMeQueue::~NVMeQueue() = default;
}

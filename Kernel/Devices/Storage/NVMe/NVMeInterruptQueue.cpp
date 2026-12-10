/*
 * Copyright (c) 2022, Pankaj R <pankydev8@gmail.com>
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#include <Kernel/Devices/BlockDevice.h>
#include <Kernel/Devices/Storage/NVMe/NVMeDefinitions.h>
#include <Kernel/Devices/Storage/NVMe/NVMeInterruptQueue.h>
#include <Kernel/Tasks/WorkQueue.h>

namespace Kernel {

ErrorOr<NonnullLockRefPtr<NVMeInterruptQueue>> NVMeInterruptQueue::try_create(PCI::Device& device, u16 qid, InterruptNumber irq, u32 q_depth, OwnPtr<Memory::Region> cq_dma_region, OwnPtr<Memory::Region> sq_dma_region, Doorbell db_regs)
{
    auto queue = TRY(adopt_nonnull_lock_ref_or_enomem(new (nothrow) NVMeInterruptQueue(device, qid, irq, q_depth, move(cq_dma_region), move(sq_dma_region), move(db_regs))));
    queue->initialize_interrupt_queue();
    return queue;
}

UNMAP_AFTER_INIT NVMeInterruptQueue::NVMeInterruptQueue(PCI::Device& device, u16 qid, InterruptNumber irq, u32 q_depth, OwnPtr<Memory::Region> cq_dma_region, OwnPtr<Memory::Region> sq_dma_region, Doorbell db_regs)
    : NVMeQueue(qid, q_depth, move(cq_dma_region), move(sq_dma_region), move(db_regs))
    , PCI::IRQHandler(device, irq)
{
}

void NVMeInterruptQueue::initialize_interrupt_queue()
{
    enable_irq();
}

bool NVMeInterruptQueue::handle_irq()
{
    bool handled = false;
    for (;;) {
        auto completion = process_one_cq();
        if (!completion.has_value())
            break;
        if (request_is_pending(completion->cmdid))
            complete_current_request(completion->cmdid, completion->status, completion->result);
        else
            dmesgln("NVMe: Ignoring completion for unknown command identifier {}", completion->cmdid);
        handled = true;
    }
    return handled;
}

void NVMeInterruptQueue::submit_sqe(NVMeSubmission& sub)
{
    NVMeQueue::submit_sqe(sub);
}

void NVMeInterruptQueue::complete_current_request(u16 cmdid, u16 status, u32 result)
{
    auto work_item_creation_result = g_io_work->try_queue([this, cmdid, status, result]() {
        NVMeQueue::complete_current_request(cmdid, status, result);
    });

    if (work_item_creation_result.is_error()) {
        Optional<NVMeIO> request_pdu;
        m_requests.with([cmdid, &request_pdu](auto& requests) {
            request_pdu = requests.take(cmdid);
        });
        if (!request_pdu.has_value())
            return;
        if (request_pdu->request)
            request_pdu->request->complete(AsyncDeviceRequest::OutOfMemory);
        if (request_pdu->end_io_handler)
            request_pdu->end_io_handler(status, result);
        request_pdu->clear();
    }
}
}

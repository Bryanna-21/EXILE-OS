/*
 * Copyright (c) 2022, Pankaj R <pankydev8@gmail.com>
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#include <AK/Time.h>
#include <Kernel/Arch/Delay.h>
#include <Kernel/Arch/Processor.h>
#include <Kernel/Devices/BlockDevice.h>
#include <Kernel/Devices/Storage/NVMe/NVMeDefinitions.h>
#include <Kernel/Devices/Storage/NVMe/NVMePollQueue.h>
#include <Kernel/Time/TimeManagement.h>

namespace Kernel {

ErrorOr<NonnullLockRefPtr<NVMePollQueue>> NVMePollQueue::try_create(u16 qid, u32 q_depth, OwnPtr<Memory::Region> cq_dma_region, OwnPtr<Memory::Region> sq_dma_region, Doorbell db_regs)
{
    return TRY(adopt_nonnull_lock_ref_or_enomem(new (nothrow) NVMePollQueue(qid, q_depth, move(cq_dma_region), move(sq_dma_region), move(db_regs))));
}

UNMAP_AFTER_INIT NVMePollQueue::NVMePollQueue(u16 qid, u32 q_depth, OwnPtr<Memory::Region> cq_dma_region, OwnPtr<Memory::Region> sq_dma_region, Doorbell db_regs)
    : NVMeQueue(qid, q_depth, move(cq_dma_region), move(sq_dma_region), move(db_regs))
{
}

void NVMePollQueue::submit_sqe(NVMeSubmission& sub)
{
    NVMeQueue::submit_sqe(sub);
    auto deadline = TimeManagement::the().monotonic_time() + Duration::from_seconds(5);
    while (request_is_pending(sub.cmdid)) {
        auto completion = process_one_cq();
        if (completion.has_value()) {
            if (request_is_pending(completion->cmdid))
                complete_current_request(completion->cmdid, completion->status, completion->result);
            else
                dmesgln("NVMe: Ignoring completion for unknown command identifier {}", completion->cmdid);
        } else {
            if (TimeManagement::the().monotonic_time() >= deadline) {
                dmesgln("NVMe: Polled queue {} command {} timed out", qid(), sub.cmdid);
                if (m_admin_queue)
                    complete_current_request(sub.cmdid, 1, 0);
                // For I/O queues, keep the request and DMA region pinned until a late
                // completion or controller reset; never free memory the device may own.
                return;
            }
            microseconds_delay(1);
        }
    }
}

}

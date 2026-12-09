/*
 * Copyright (c) 2021, Pankaj R <pankydev8@gmail.com>
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#pragma once

#include <AK/AtomicRefCounted.h>
#include <AK/HashMap.h>
#include <AK/NonnullOwnPtr.h>
#include <AK/OwnPtr.h>
#include <AK/Types.h>
#include <Kernel/Arch/MemoryFences.h>
#include <Kernel/Bus/PCI/Device.h>
#include <Kernel/Devices/Storage/NVMe/NVMeDefinitions.h>
#include <Kernel/Interrupts/IRQHandler.h>
#include <Kernel/Library/LockRefPtr.h>
#include <Kernel/Library/NonnullLockRefPtr.h>
#include <Kernel/Locking/Spinlock.h>
#include <Kernel/Memory/MemoryManager.h>
#include <Kernel/Memory/TypedMapping.h>
#include <Kernel/Tasks/DeprecatedWaitQueue.h>

namespace Kernel {

struct DoorbellRegister {
    u32 sq_tail;
    u32 cq_head;
};

struct Doorbell {
    Memory::TypedMapping<u32 volatile> mmio_sq_tail;
    Memory::TypedMapping<u32 volatile> mmio_cq_head;
    Memory::TypedMapping<DoorbellRegister volatile> dbbuf_shadow;
    Memory::TypedMapping<DoorbellRegister volatile> dbbuf_eventidx;
};

enum class QueueType {
    Polled,
    IRQ
};

class AsyncBlockDeviceRequest;

struct NVMeCompletionInfo {
    u16 cmdid;
    u16 status;
    u32 result;
};

struct NVMeIO {
    void clear()
    {
        request = nullptr;
        end_io_handler = nullptr;
        dma_region = nullptr;
    }
    RefPtr<AsyncBlockDeviceRequest> request;
    Function<void(u16 status, u32 result)> end_io_handler;
    OwnPtr<Memory::Region> dma_region;
};

class NVMeController;
class NVMeQueue : public AtomicRefCounted<NVMeQueue> {
public:
    static ErrorOr<NonnullLockRefPtr<NVMeQueue>> try_create(NVMeController& device, u16 qid, Optional<InterruptNumber> irq, u32 q_depth, OwnPtr<Memory::Region> cq_dma_region, OwnPtr<Memory::Region> sq_dma_region, Doorbell db_regs, QueueType queue_type);
    bool is_admin_queue() { return m_admin_queue; }
    u16 submit_sync_sqe(NVMeSubmission&, u32* result_out = nullptr);
    void read(AsyncBlockDeviceRequest& request, u16 nsid, u64 index, u32 count, NonnullOwnPtr<Memory::Region> dma_region);
    void write(AsyncBlockDeviceRequest& request, u16 nsid, u64 index, u32 count, NonnullOwnPtr<Memory::Region> dma_region);
    virtual void submit_sqe(NVMeSubmission&);
    virtual ~NVMeQueue();

protected:
    Optional<NVMeCompletionInfo> process_one_cq();
    bool request_is_pending(u16 cmdid);

    // Updates the shadow buffer and returns if mmio is needed
    bool update_shadow_buf(u16 new_value, volatile u32* dbbuf, volatile u32* ei)
    {
        u32 const old = *dbbuf;

        *dbbuf = new_value;
        full_memory_fence();

        bool need_mmio = static_cast<u16>(new_value - *ei - 1) < static_cast<u16>(new_value - old);
        return need_mmio;
    }

    void update_sq_doorbell()
    {
        full_memory_fence();
        if (m_db_regs.dbbuf_shadow.paddr.is_null()
            || update_shadow_buf(m_sq_tail, &m_db_regs.dbbuf_shadow->sq_tail, &m_db_regs.dbbuf_eventidx->sq_tail))
            *m_db_regs.mmio_sq_tail = m_sq_tail;
    }

    NVMeQueue(u16 qid, u32 q_depth, OwnPtr<Memory::Region> cq_dma_region, OwnPtr<Memory::Region> sq_dma_region, Doorbell db_regs);

    Optional<u16> reserve_request_cid(NVMeIO request_pdu);

    virtual void complete_current_request(u16 cmdid, u16 status, u32 result);

private:
    void complete_current_request_impl(u16 status, u32 result, NVMeIO& request_pdu);
    bool cqe_available();
    void update_cqe_head();
    void update_cq_doorbell()
    {
        full_memory_fence();
        if (m_db_regs.dbbuf_shadow.paddr.is_null()
            || update_shadow_buf(m_cq_head, &m_db_regs.dbbuf_shadow->cq_head, &m_db_regs.dbbuf_eventidx->cq_head))
            *m_db_regs.mmio_cq_head = m_cq_head;
    }

protected:
    SpinlockProtected<HashMap<u16, NVMeIO>, LockRank::None> m_requests;

private:
    u16 m_qid {};
    u8 m_cq_valid_phase { 1 };
    u16 m_sq_tail {};
    u16 m_cq_head {};
    bool m_admin_queue { false };
    bool m_requests_capacity_ready { false };
    u32 m_qdepth {};
    u32 m_tag { 0 }; // accessed under m_requests lock; reserves unique command IDs
    Spinlock<LockRank::Interrupts> m_sq_lock {};
    Spinlock<LockRank::Interrupts> m_cq_lock {};
    OwnPtr<Memory::Region> m_cq_dma_region;
    Span<NVMeSubmission> m_sqe_array;
    OwnPtr<Memory::Region> m_sq_dma_region;
    Span<NVMeCompletion> m_cqe_array;
    DeprecatedWaitQueue m_sync_wait_queue;
    Doorbell m_db_regs;
};
}

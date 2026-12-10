/*
 * Copyright (c) 2021, Pankaj R <pankydev8@gmail.com>
 * Copyright (c) 2022, the SerenityOS developers.
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#include <AK/Format.h>
#include <AK/Types.h>
#include <Kernel/Arch/Delay.h>
#include <Kernel/Arch/Interrupts.h>
#include <Kernel/Arch/MemoryFences.h>
#include <Kernel/Arch/SafeMem.h>
#include <Kernel/Boot/CommandLine.h>
#include <Kernel/Bus/PCI/API.h>
#include <Kernel/Bus/PCI/BarMapping.h>
#include <Kernel/Devices/Device.h>
#include <Kernel/Devices/Storage/NVMe/NVMeController.h>
#include <Kernel/Devices/Storage/StorageManagement.h>
#include <Kernel/Library/LockRefPtr.h>
#include <Kernel/Sections.h>

namespace Kernel {

UNMAP_AFTER_INIT ErrorOr<NonnullRefPtr<NVMeController>> NVMeController::try_initialize(Kernel::PCI::DeviceIdentifier const& device_identifier, bool is_queue_polled)
{
    // Stop firmware-owned DMA before inspecting or resetting the controller.
    PCI::disable_bus_mastering(device_identifier);
    auto controller = TRY(adopt_nonnull_ref_or_enomem(new NVMeController(device_identifier, StorageManagement::generate_relative_nvme_controller_id({}))));
    auto initialization_result = controller->initialize(is_queue_polled);
    if (initialization_result.is_error()) {
        PCI::disable_bus_mastering(device_identifier);
        if (!controller->m_controller_regs.paddr.is_null()) {
            auto reset_result = controller->reset_controller();
            if (reset_result.is_error())
                dmesgln_pci(*controller, "Failed to quiesce NVMe controller after initialization failure");
        }
        return initialization_result.release_error();
    }
    return controller;
}

UNMAP_AFTER_INIT NVMeController::NVMeController(const PCI::DeviceIdentifier& device_identifier, u32 hardware_relative_controller_id)
    : PCI::Device(const_cast<PCI::DeviceIdentifier&>(device_identifier))
    , StorageController(hardware_relative_controller_id)
{
}

UNMAP_AFTER_INIT ErrorOr<void> NVMeController::initialize(bool is_queue_polled)
{
    // Request at most one queue per CPU. The controller may grant fewer;
    // Set Features negotiation below determines the actual number.
    auto requested_queue_count = min(Processor::count(), 255u);
    if (requested_queue_count == 0)
        return ENOTSUP;
    m_nr_io_queues = static_cast<u16>(requested_queue_count);
    auto queue_type = is_queue_polled ? QueueType::Polled : QueueType::IRQ;

    auto bar_type = PCI::get_BAR_space_type(PCI::get_BAR(device_identifier(), PCI::HeaderType0BaseRegister::BAR0));
    if (bar_type != PCI::BARSpaceType::Memory32BitSpace && bar_type != PCI::BARSpaceType::Memory64BitSpace)
        return ENOTSUP;
    m_bar_size = PCI::get_BAR_space_size(device_identifier(), PCI::HeaderType0BaseRegister::BAR0);
    if (m_bar_size < sizeof(ControllerRegister))
        return ENOTSUP;
    m_bar = TRY(PCI::get_bar_address(device_identifier(), PCI::HeaderType0BaseRegister::BAR0));
    // Do not let firmware-owned queues continue DMA while the driver replaces
    // controller state. MMIO remains enabled for the reset and capability reads.
    PCI::disable_bus_mastering(device_identifier());
    PCI::enable_memory_space(device_identifier());
    static_assert(sizeof(ControllerRegister) == REG_SQ0TDBL_START);
    static_assert(sizeof(NVMeSubmission) == (1 << SQ_WIDTH));

    // Map only until doorbell register for the controller
    // Queues will individually map the doorbell register respectively
    m_controller_regs = TRY(Memory::map_typed_writable<ControllerRegister volatile>(m_bar));

    auto caps = m_controller_regs->cap;
    m_ready_timeout = Duration::from_milliseconds((CAP_TO(caps) + 1) * 500); // CAP.TO is in 500ms units

    calculate_doorbell_stride();
    auto doorbell_stride = static_cast<size_t>(4u) << m_dbl_stride;
    auto minimum_one_io_queue_end = static_cast<size_t>(REG_SQ0TDBL_START) + (3 * doorbell_stride) + sizeof(u32);
    if (minimum_one_io_queue_end > m_bar_size)
        return ENOTSUP;
    auto maximum_io_queues_from_bar = (m_bar_size - static_cast<size_t>(REG_SQ0TDBL_START) - doorbell_stride - sizeof(u32)) / (2 * doorbell_stride);
    m_nr_io_queues = min(m_nr_io_queues, static_cast<u16>(min(maximum_io_queues_from_bar, static_cast<size_t>(0xffff))));

    // Keep the admin queue polled during initialization. This lets us negotiate
    // the actual I/O queue count before reserving interrupt vectors.
    TRY(create_admin_queue(QueueType::Polled));
    VERIFY(m_admin_queue_ready == true);

    // CAP.MQES is zero-based; MQES() converts it to the actual maximum depth.
    if (IO_QUEUE_SIZE > MQES(caps)) {
        dmesgln_pci(*this, "NVMe controller supports only {} queue entries; {} are required", MQES(caps), IO_QUEUE_SIZE);
        return ENOTSUP;
    }
    dbgln_if(NVME_DEBUG, "NVMe: IO queue depth is: {}", IO_QUEUE_SIZE);

    TRY(identify_and_init_controller());
    TRY(m_queues.try_ensure_capacity(m_nr_io_queues));
    if (queue_type == QueueType::IRQ) {
        auto irq_type_or_error = reserve_irqs(m_nr_io_queues, PCI::AllowedInterruptTypes::PinAndMSIAndMSIX);
        if (irq_type_or_error.is_error()) {
            dmesgln_pci(*this, "No usable NVMe interrupt route; falling back to polled queues");
            m_irq_type.clear();
            queue_type = QueueType::Polled;
        } else {
            m_irq_type = irq_type_or_error.release_value();
        }
    }

    for (u16 qid = 1; qid <= m_nr_io_queues; ++qid)
        TRY(create_io_queue(static_cast<u8>(qid), queue_type));
    TRY(identify_and_init_namespaces());
    return {};
}

bool NVMeController::wait_for_ready(bool expected_ready_bit_value)
{
    constexpr size_t one_ms_io_delay = 1000;
    auto wait_iterations = m_ready_timeout.to_milliseconds();

    u32 expected_rdy = expected_ready_bit_value ? 1 : 0;
    while (((m_controller_regs->csts >> CSTS_RDY_BIT) & 0x1) != expected_rdy) {
        microseconds_delay(one_ms_io_delay);

        if (--wait_iterations == 0) {
            if (((m_controller_regs->csts >> CSTS_RDY_BIT) & 0x1) != expected_rdy) {
                dbgln_if(NVME_DEBUG, "NVMEController: CSTS.RDY still not set to {} after {} ms", expected_rdy, m_ready_timeout.to_milliseconds());
                return false;
            }
            break;
        }
    }
    return true;
}

ErrorOr<void> NVMeController::reset_controller()
{
    if ((m_controller_regs->cc & (1 << CC_EN_BIT)) != 0) {
        // If the EN bit is already set, we need to wait
        // until the RDY bit is 1, otherwise the behavior is undefined
        if (!wait_for_ready(true))
            return Error::from_errno(ETIMEDOUT);
    }

    auto cc = m_controller_regs->cc;

    cc = cc & ~(1 << CC_EN_BIT);

    m_controller_regs->cc = cc;

    full_memory_fence();

    // Wait until the RDY bit is cleared
    if (!wait_for_ready(false))
        return Error::from_errno(ETIMEDOUT);

    return {};
}

ErrorOr<void> NVMeController::start_controller()
{
    if (!(m_controller_regs->cc & (1 << CC_EN_BIT))) {
        // If the EN bit is not already set, we need to wait
        // until the RDY bit is 0, otherwise the behavior is undefined
        if (!wait_for_ready(false))
            return Error::from_errno(ETIMEDOUT);
    }

    auto cc = m_controller_regs->cc;

    cc = cc | (1 << CC_EN_BIT);
    cc = cc | (CQ_WIDTH << CC_IOCQES_BIT);
    cc = cc | (SQ_WIDTH << CC_IOSQES_BIT);

    // Make all queue and DMA structures visible before enabling the controller.
    store_memory_fence();
    m_controller_regs->cc = cc;

    full_memory_fence();

    // Wait until the RDY bit is set
    if (!wait_for_ready(true))
        return Error::from_errno(ETIMEDOUT);

    return {};
}

UNMAP_AFTER_INIT void NVMeController::set_admin_q_depth()
{
    // Queue depth is 0 based
    u16 queue_depth = ADMIN_QUEUE_SIZE - 1;
    m_controller_regs->aqa = queue_depth | (queue_depth << AQA_ACQ_SHIFT);
}

UNMAP_AFTER_INIT ErrorOr<void> NVMeController::identify_and_init_namespaces()
{

    RefPtr<Memory::PhysicalRAMPage> prp_dma_buffer;
    OwnPtr<Memory::Region> prp_dma_region;
    auto namespace_data_struct = TRY(ByteBuffer::create_zeroed(NVMe_IDENTIFY_SIZE));
    u32 active_namespace_list[NVMe_IDENTIFY_SIZE / sizeof(u32)];

    {
        // DMA memory is explicitly non-cacheable; queue handoffs are fenced.
        auto buffer = TRY(MM.allocate_dma_buffer_page("Identify PRP"sv, Memory::Region::Access::ReadWrite, prp_dma_buffer, Memory::MemoryType::NonCacheable));
        prp_dma_region = move(buffer);
    }

    // Get the active namespace
    {
        NVMeSubmission sub {};
        u16 status = 0;
        memset(prp_dma_region->vaddr().as_ptr(), 0, NVMe_IDENTIFY_SIZE);
        sub.op = OP_ADMIN_IDENTIFY;
        sub.identify.data_ptr.prp1 = reinterpret_cast<u64>(AK::convert_between_host_and_little_endian(prp_dma_buffer->paddr().as_ptr()));
        sub.identify.cns = NVMe_CNS_ID_ACTIVE_NS & 0xff;
        status = submit_admin_command(sub, true);
        if (status) {
            dmesgln_pci(*this, "Failed to identify active namespace command");
            return EFAULT;
        }
        if (void* fault_at; !safe_memcpy(active_namespace_list, prp_dma_region->vaddr().as_ptr(), NVMe_IDENTIFY_SIZE, fault_at)) {
            return EFAULT;
        }
    }
    // Get the NAMESPACE attributes
    {
        NVMeSubmission sub {};
        IdentifyNamespace id_ns {};
        u16 status = 0;
        for (auto nsid : active_namespace_list) {
            memset(prp_dma_region->vaddr().as_ptr(), 0, NVMe_IDENTIFY_SIZE);
            // Invalid NS
            if (nsid == 0)
                break;
            sub.op = OP_ADMIN_IDENTIFY;
            sub.identify.data_ptr.prp1 = reinterpret_cast<u64>(AK::convert_between_host_and_little_endian(prp_dma_buffer->paddr().as_ptr()));
            sub.identify.cns = NVMe_CNS_ID_NS & 0xff;
            sub.identify.nsid = nsid;
            status = submit_admin_command(sub, true);
            if (status) {
                dmesgln_pci(*this, "Failed identify namespace with nsid {}", nsid);
                return EFAULT;
            }
            static_assert(sizeof(IdentifyNamespace) == NVMe_IDENTIFY_SIZE);
            if (void* fault_at; !safe_memcpy(&id_ns, prp_dma_region->vaddr().as_ptr(), NVMe_IDENTIFY_SIZE, fault_at)) {
                return EFAULT;
            }
            auto [block_counts, lba_size] = get_ns_features(id_ns);
            if (block_counts == 0 || lba_size < 9 || lba_size >= sizeof(size_t) * 8 || (static_cast<size_t>(1) << lba_size) > PAGE_SIZE) {
                dmesgln_pci(*this, "Unsupported NVMe namespace geometry: {} blocks, LBA exponent {}", block_counts, lba_size);
                return ENOTSUP;
            }
            auto block_size = static_cast<size_t>(1u << lba_size);

            dbgln_if(NVME_DEBUG, "NVMe: Block count is {} and Block size is {}", block_counts, block_size);

            // NVMe NSZE is a block count; StorageDevice stores the inclusive final LBA.
            TRY(m_namespaces.try_append(TRY(NVMeNameSpace::create(*this, TRY(m_queues.clone()), nsid, block_counts - 1, block_size))));
            m_device_count++;
            dbgln_if(NVME_DEBUG, "NVMe: Initialized namespace with NSID: {}", nsid);
        }
    }
    return {};
}

ErrorOr<void> NVMeController::identify_and_init_controller()
{
    RefPtr<Memory::PhysicalRAMPage> prp_dma_buffer;
    OwnPtr<Memory::Region> prp_dma_region;
    IdentifyController ctrl {};

    {
        // DMA memory is explicitly non-cacheable; queue handoffs are fenced.
        auto buffer = TRY(MM.allocate_dma_buffer_page("Identify PRP"sv, Memory::Region::Access::ReadWrite, prp_dma_buffer, Memory::MemoryType::NonCacheable));
        prp_dma_region = move(buffer);
    }

    // Check if the controller supports shadow doorbell
    {
        NVMeSubmission sub {};
        u16 status = 0;
        memset(prp_dma_region->vaddr().as_ptr(), 0, NVMe_IDENTIFY_SIZE);
        sub.op = OP_ADMIN_IDENTIFY;
        sub.identify.data_ptr.prp1 = reinterpret_cast<u64>(AK::convert_between_host_and_little_endian(prp_dma_buffer->paddr().as_ptr()));
        sub.identify.cns = NVMe_CNS_ID_CTRL & 0xff;
        status = submit_admin_command(sub, true);
        if (status) {
            dmesgln_pci(*this, "Failed to identify active namespace command");
            return EFAULT;
        }
        if (void* fault_at; !safe_memcpy(&ctrl, prp_dma_region->vaddr().as_ptr(), NVMe_IDENTIFY_SIZE, fault_at)) {
            return EFAULT;
        }
    }

    // The Number of Queues feature must be negotiated before any I/O
    // completion or submission queues are created. Both requested fields are
    // zero-based, as are the returned allocated counts.
    NVMeSubmission queue_count_command {};
    queue_count_command.op = OP_ADMIN_SET_FEATURES;
    queue_count_command.generic.cdw10 = FEATURE_NUMBER_OF_QUEUES;
    auto requested_zero_based = static_cast<u32>(m_nr_io_queues - 1);
    queue_count_command.generic.cdw11 = requested_zero_based | (requested_zero_based << 16);
    u32 queue_count_result = 0;
    auto queue_count_status = submit_admin_command(queue_count_command, true, &queue_count_result);
    if (queue_count_status) {
        dmesgln_pci(*this, "NVMe controller rejected Number of Queues negotiation");
        return ENOTSUP;
    }

    auto allocated_completion_queues = (queue_count_result & 0xffff) + 1;
    auto allocated_submission_queues = ((queue_count_result >> 16) & 0xffff) + 1;
    auto allocated_queue_pairs = min(allocated_completion_queues, allocated_submission_queues);
    m_nr_io_queues = static_cast<u16>(min<u32>(m_nr_io_queues, allocated_queue_pairs));
    if (m_nr_io_queues == 0)
        return ENOTSUP;
    dmesgln_pci(*this, "NVMe negotiated {} I/O queue pairs", m_nr_io_queues);

    if (ctrl.oacs & ID_CTRL_SHADOW_DBBUF_MASK) {
        OwnPtr<Memory::Region> dbbuf_dma_region;
        OwnPtr<Memory::Region> eventidx_dma_region;

        {
            // DMA memory is explicitly non-cacheable; queue handoffs are fenced.
            auto buffer = TRY(MM.allocate_dma_buffer_page("shadow dbbuf"sv, Memory::Region::Access::ReadWrite, m_dbbuf_shadow_page, Memory::MemoryType::NonCacheable));
            dbbuf_dma_region = move(buffer);
            memset(dbbuf_dma_region->vaddr().as_ptr(), 0, PAGE_SIZE);
        }

        {
            // DMA memory is explicitly non-cacheable; queue handoffs are fenced.
            auto buffer = TRY(MM.allocate_dma_buffer_page("eventidx"sv, Memory::Region::Access::ReadWrite, m_dbbuf_eventidx_page, Memory::MemoryType::NonCacheable));
            eventidx_dma_region = move(buffer);
            memset(eventidx_dma_region->vaddr().as_ptr(), 0, PAGE_SIZE);
        }

        {
            NVMeSubmission sub {};
            sub.op = OP_ADMIN_DBBUF_CONFIG;
            sub.dbbuf_cmd.data_ptr.prp1 = reinterpret_cast<u64>(AK::convert_between_host_and_little_endian(m_dbbuf_shadow_page->paddr().as_ptr()));
            sub.dbbuf_cmd.data_ptr.prp2 = reinterpret_cast<u64>(AK::convert_between_host_and_little_endian(m_dbbuf_eventidx_page->paddr().as_ptr()));

            auto dbbuf_status = submit_admin_command(sub, true);
            if (dbbuf_status) {
                dmesgln_pci(*this, "NVMe shadow doorbell configuration failed; using MMIO doorbells");
                m_dbbuf_shadow_page = nullptr;
                m_dbbuf_eventidx_page = nullptr;
            } else {
                dbgln_if(NVME_DEBUG, "Shadow doorbell Enabled!");
            }
        }
    }

    return {};
}

UNMAP_AFTER_INIT NVMeController::NSFeatures NVMeController::get_ns_features(IdentifyNamespace& identify_data_struct)
{
    auto flbas = identify_data_struct.flbas & FLBA_SIZE_MASK;
    auto namespace_size = identify_data_struct.nsze;
    auto lba_format = identify_data_struct.lbaf[flbas];

    auto lba_size = (lba_format & LBA_SIZE_MASK) >> 16;
    return { namespace_size, static_cast<u8>(lba_size) };
}

LockRefPtr<StorageDevice> NVMeController::device(u32 index) const
{
    // FIXME: Remove this once we get rid of this hacky method in the future.
    auto device = m_namespaces.at(index);
    return *device;
}

size_t NVMeController::devices_count() const
{
    return m_device_count;
}

ErrorOr<void> NVMeController::reset()
{
    TRY(reset_controller());
    TRY(start_controller());
    return {};
}

void NVMeController::complete_current_request([[maybe_unused]] AsyncDeviceRequest::RequestResult result)
{
    VERIFY_NOT_REACHED();
}

UNMAP_AFTER_INIT ErrorOr<void> NVMeController::create_admin_queue(QueueType queue_type)
{
    OwnPtr<Memory::Region> cq_dma_region;
    Vector<NonnullRefPtr<Memory::PhysicalRAMPage>> cq_dma_pages;
    OwnPtr<Memory::Region> sq_dma_region;
    Vector<NonnullRefPtr<Memory::PhysicalRAMPage>> sq_dma_pages;
    set_admin_q_depth();
    auto cq_size = round_up_to_power_of_two(CQ_SIZE(ADMIN_QUEUE_SIZE), 4096);
    auto sq_size = round_up_to_power_of_two(SQ_SIZE(ADMIN_QUEUE_SIZE), 4096);
    // Stop any firmware-owned DMA before replacing its queue state.
    PCI::disable_bus_mastering(device_identifier());
    auto maybe_error = reset_controller();
    if (maybe_error.is_error()) {
        dmesgln_pci(*this, "Failed to reset the NVMe controller");
        return maybe_error;
    }
    {
        // DMA memory is explicitly non-cacheable; queue handoffs are fenced.
        auto buffer = TRY(MM.allocate_dma_buffer_pages(cq_size, "Admin CQ queue"sv, Memory::Region::Access::ReadWrite, cq_dma_pages, Memory::MemoryType::NonCacheable));
        cq_dma_region = move(buffer);
    }

    // Phase bit is important to determine completion, so zero out the space
    // so that we don't get any garbage phase bit value
    memset(cq_dma_region->vaddr().as_ptr(), 0, cq_size);

    {
        // DMA memory is explicitly non-cacheable; queue handoffs are fenced.
        auto buffer = TRY(MM.allocate_dma_buffer_pages(sq_size, "Admin SQ queue"sv, Memory::Region::Access::ReadWrite, sq_dma_pages, Memory::MemoryType::NonCacheable));
        sq_dma_region = move(buffer);
    }
    auto doorbell_stride = static_cast<size_t>(4u) << m_dbl_stride;
    auto admin_sq_doorbell_offset = static_cast<size_t>(REG_SQ0TDBL_START);
    auto admin_cq_doorbell_offset = admin_sq_doorbell_offset + doorbell_stride;
    if (admin_cq_doorbell_offset > m_bar_size || sizeof(u32) > m_bar_size - admin_cq_doorbell_offset)
        return ENOTSUP;
    auto sq_doorbell = TRY(Memory::map_typed_writable<u32 volatile>(m_bar.offset(admin_sq_doorbell_offset)));
    auto cq_doorbell = TRY(Memory::map_typed_writable<u32 volatile>(m_bar.offset(admin_cq_doorbell_offset)));
    Doorbell doorbell = {
        .mmio_sq_tail = move(sq_doorbell),
        .mmio_cq_head = move(cq_doorbell),
        .dbbuf_shadow = {},
        .dbbuf_eventidx = {},
    };

    Optional<InterruptNumber> irq;
    if (queue_type == QueueType::IRQ)
        irq = TRY(allocate_irq(0)); // Admin queue always uses the 0th index when using MSIx

    // Allocate and construct the software queue before exposing its DMA pages
    // to the controller. Queue construction can fail under memory pressure.
    auto admin_queue = TRY(NVMeQueue::try_create(*this, 0, irq, ADMIN_QUEUE_SIZE, move(cq_dma_region), move(sq_dma_region), move(doorbell), queue_type));

    // Publish the initialized admin queues before handing their addresses to the controller.
    store_memory_fence();
    m_controller_regs->acq = reinterpret_cast<u64>(AK::convert_between_host_and_little_endian(cq_dma_pages.first()->paddr().as_ptr()));
    m_controller_regs->asq = reinterpret_cast<u64>(AK::convert_between_host_and_little_endian(sq_dma_pages.first()->paddr().as_ptr()));

    bool start_attempted = false;
    ScopeGuard cleanup = [&] {
        if (!start_attempted)
            return;
        PCI::disable_bus_mastering(device_identifier());
        auto reset_result = reset_controller();
        if (reset_result.is_error())
            dmesgln_pci(*this, "Failed to quiesce NVMe controller after admin queue start failure");
    };

    PCI::enable_bus_mastering(device_identifier());
    start_attempted = true;
    maybe_error = start_controller();
    if (maybe_error.is_error()) {
        dmesgln_pci(*this, "Failed to restart the NVMe controller");
        return maybe_error;
    }

    m_admin_queue = move(admin_queue);
    set_admin_queue_ready_flag();
    start_attempted = false;

    dbgln_if(NVME_DEBUG, "NVMe: Admin queue created");
    return {};
}

UNMAP_AFTER_INIT ErrorOr<void> NVMeController::create_io_queue(u8 qid, QueueType queue_type)
{
    auto doorbell_stride = static_cast<size_t>(4u) << m_dbl_stride;
    auto queue_doorbell_offset = (2 * static_cast<size_t>(qid)) * doorbell_stride;
    auto sq_doorbell_offset = static_cast<size_t>(REG_SQ0TDBL_START) + queue_doorbell_offset;
    auto cq_doorbell_offset = sq_doorbell_offset + doorbell_stride;
    if (cq_doorbell_offset > m_bar_size || sizeof(u32) > m_bar_size - cq_doorbell_offset)
        return ENOTSUP;

    auto sq_doorbell = TRY(Memory::map_typed_writable<u32 volatile>(m_bar.offset(sq_doorbell_offset)));
    auto cq_doorbell = TRY(Memory::map_typed_writable<u32 volatile>(m_bar.offset(cq_doorbell_offset)));
    Memory::TypedMapping<DoorbellRegister volatile> shadow_doorbell_regs {};
    Memory::TypedMapping<DoorbellRegister volatile> eventidx_doorbell_regs {};

    // Shadow doorbell and event-index buffers are packed u32 entries; unlike
    // MMIO doorbells, they do not use CAP.DSTRD spacing.
    auto shadow_doorbell_offset = (2 * static_cast<size_t>(qid)) * sizeof(u32);
    if (shadow_doorbell_offset > PAGE_SIZE || sizeof(DoorbellRegister) > PAGE_SIZE - shadow_doorbell_offset)
        return ENOTSUP;
    if (!m_dbbuf_shadow_page.is_null() && !m_dbbuf_eventidx_page.is_null()) {
        shadow_doorbell_regs = TRY(Memory::map_typed_writable<DoorbellRegister volatile>(m_dbbuf_shadow_page->paddr().offset(shadow_doorbell_offset), Memory::MemoryType::NonCacheable));
        eventidx_doorbell_regs = TRY(Memory::map_typed_writable<DoorbellRegister volatile>(m_dbbuf_eventidx_page->paddr().offset(shadow_doorbell_offset), Memory::MemoryType::NonCacheable));
    }

    Doorbell doorbell = {
        .mmio_sq_tail = move(sq_doorbell),
        .mmio_cq_head = move(cq_doorbell),
        .dbbuf_shadow = move(shadow_doorbell_regs),
        .dbbuf_eventidx = move(eventidx_doorbell_regs),
    };

    Optional<InterruptNumber> irq;
    if (queue_type == QueueType::IRQ) {
        // MSI-X has one vector per queue. MSI and legacy INTx share vector 0.
        auto irq_index = m_irq_type.has_value() && m_irq_type.value() == PCI::InterruptType::MSIX ? qid - 1 : 0;
        irq = TRY(allocate_irq(irq_index));
    }

    OwnPtr<Memory::Region> cq_dma_region;
    Vector<NonnullRefPtr<Memory::PhysicalRAMPage>> cq_dma_pages;
    OwnPtr<Memory::Region> sq_dma_region;
    Vector<NonnullRefPtr<Memory::PhysicalRAMPage>> sq_dma_pages;
    auto cq_size = round_up_to_power_of_two(CQ_SIZE(IO_QUEUE_SIZE), 4096);
    auto sq_size = round_up_to_power_of_two(SQ_SIZE(IO_QUEUE_SIZE), 4096);

    {
        auto buffer = TRY(MM.allocate_dma_buffer_pages(cq_size, "IO CQ queue"sv, Memory::Region::Access::ReadWrite, cq_dma_pages, Memory::MemoryType::NonCacheable));
        cq_dma_region = move(buffer);
    }
    memset(cq_dma_region->vaddr().as_ptr(), 0, cq_size);

    {
        auto buffer = TRY(MM.allocate_dma_buffer_pages(sq_size, "IO SQ queue"sv, Memory::Region::Access::ReadWrite, sq_dma_pages, Memory::MemoryType::NonCacheable));
        sq_dma_region = move(buffer);
    }

    // Construct all software state before asking the controller to DMA to the
    // queue pages. If allocation fails, no hardware queue has been created.
    auto queue = TRY(NVMeQueue::try_create(*this, qid, irq, IO_QUEUE_SIZE, move(cq_dma_region), move(sq_dma_region), move(doorbell), queue_type));

    bool completion_queue_created = false;
    ScopeGuard cleanup = [&] {
        if (!completion_queue_created)
            return;
        PCI::disable_bus_mastering(device_identifier());
        auto reset_result = reset_controller();
        if (reset_result.is_error())
            dmesgln_pci(*this, "Failed to reset NVMe controller after partial I/O queue creation");
    };

    {
        NVMeSubmission sub {};
        sub.op = OP_ADMIN_CREATE_COMPLETION_QUEUE;
        sub.create_cq.prp1 = reinterpret_cast<u64>(AK::convert_between_host_and_little_endian(cq_dma_pages.first()->paddr().as_ptr()));
        sub.create_cq.cqid = qid;
        sub.create_cq.qsize = AK::convert_between_host_and_little_endian(IO_QUEUE_SIZE - 1);
        auto flags = (queue_type == QueueType::IRQ) ? QUEUE_IRQ_ENABLED : QUEUE_IRQ_DISABLED;
        flags |= QUEUE_PHY_CONTIGUOUS;
        if (m_irq_type.has_value() && m_irq_type.value() == PCI::InterruptType::MSIX)
            sub.create_cq.irq_vector = qid - 1;
        else
            sub.create_cq.irq_vector = 0;
        sub.create_cq.cq_flags = AK::convert_between_host_and_little_endian(flags & 0xFFFF);
        if (submit_admin_command(sub, true) != 0)
            return EIO;
        completion_queue_created = true;
    }

    {
        NVMeSubmission sub {};
        sub.op = OP_ADMIN_CREATE_SUBMISSION_QUEUE;
        sub.create_sq.prp1 = reinterpret_cast<u64>(AK::convert_between_host_and_little_endian(sq_dma_pages.first()->paddr().as_ptr()));
        sub.create_sq.sqid = qid;
        sub.create_sq.qsize = AK::convert_between_host_and_little_endian(IO_QUEUE_SIZE - 1);
        auto flags = QUEUE_PHY_CONTIGUOUS;
        sub.create_sq.cqid = qid;
        sub.create_sq.sq_flags = AK::convert_between_host_and_little_endian(flags);
        if (submit_admin_command(sub, true) != 0)
            return EIO;
    }

    if (m_queues.try_append(move(queue)).is_error())
        return ENOMEM;
    completion_queue_created = false;
    dbgln_if(NVME_DEBUG, "NVMe: Created IO Queue with QID{}", qid);
    return {};
}
}

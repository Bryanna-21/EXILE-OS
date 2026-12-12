use super::*;

#[test]
fn runtime_initialization_order_is_enforced() {
    let mut runtime = runtime::Runtime::new();
    assert!(runtime.traps_ready().is_err());
    runtime.memory_ready(true).unwrap();
    runtime.traps_ready().unwrap();
    runtime.controller_ready(controller::Caps {
        mmio_mapped: true,
        madt_valid: true,
        pic_available: true,
    }).unwrap();
    runtime.timer_ready(timer::TickConfig { hz: 250, max_deferred: 4 }).unwrap();
    runtime.scheduler_ready(true).unwrap();
    runtime.enter_running(true).unwrap();
    assert_eq!(runtime.phase(), phase::Phase::Running);
}

#[test]
fn running_requires_preflight() {
    let mut runtime = runtime::Runtime::new();
    runtime.memory_ready(true).unwrap();
    runtime.traps_ready().unwrap();
    runtime.controller_ready(controller::Caps {
        mmio_mapped: false,
        madt_valid: false,
        pic_available: true,
    }).unwrap();
    runtime.timer_ready(timer::TickConfig { hz: 100, max_deferred: 1 }).unwrap();
    runtime.scheduler_ready(true).unwrap();
    assert!(runtime.enter_running(false).is_err());
}

#[test]
fn physical_ranges_are_checked() {
    assert!(memory::PhysRange { start: u64::MAX - 4095, bytes: 8192 }.validate().is_err());
    assert!(memory::PhysRange { start: 3, bytes: 4096 }.validate().is_err());
    assert!(memory::PhysRange { start: 4096, bytes: 4096 }.validate().is_ok());
}

#[test]
fn writable_executable_mapping_is_rejected() {
    let permissions = permissions::Permissions { read: true, write: true, execute: true, user: false };
    assert_eq!(permissions.validate(), Err(error::K2Error::WritableExecutable));
}

#[test]
fn failed_rollback_poisons_transaction() {
    let mut transaction = transaction::MappingTransaction::new();
    transaction.apply().unwrap();
    transaction.rollback_required().unwrap();
    assert_eq!(transaction.rollback(false), Err(error::K2Error::Backend));
    assert_eq!(transaction.state(), transaction::TxState::Poisoned);
}

#[test]
fn trap_loading_requires_interrupts_disabled() {
    let mut traps = trap::TrapLifecycle::new();
    traps.tables_built().unwrap();
    assert_eq!(traps.loaded(false), Err(error::K2Error::InterruptsActive));
}

#[test]
fn irq_cannot_claim_exception_vector() {
    assert!(irq::validate_route(irq::IrqRoute { vector: 14, source: 1, generation: 1 }).is_err());
}

#[test]
fn controller_has_explicit_pic_fallback() {
    assert_eq!(
        controller::select(controller::Caps {
            mmio_mapped: false,
            madt_valid: true,
            pic_available: true,
        }),
        Ok(controller::Controller::Pic)
    );
}

#[test]
fn runqueue_preserves_priority_and_fifo_order() {
    let mut queue = runqueue::RunQueue::<4>::new();
    queue.push(runqueue::Entry { id: 1, priority: 2 }).unwrap();
    queue.push(runqueue::Entry { id: 2, priority: 7 }).unwrap();
    queue.push(runqueue::Entry { id: 3, priority: 7 }).unwrap();
    assert_eq!(queue.pop().unwrap().id, 2);
    assert_eq!(queue.pop().unwrap().id, 3);
}

#[test]
fn scheduler_yields_current_thread() {
    let mut scheduler = scheduler::Scheduler::<4>::new();
    scheduler.enqueue(11, 1).unwrap();
    scheduler.enqueue(12, 3).unwrap();
    assert_eq!(scheduler.schedule().unwrap(), Some(12));
    scheduler.yield_current(1).unwrap();
    assert_eq!(scheduler.schedule().unwrap(), Some(11));
}

#[test]
fn stack_retirement_requires_quiescence() {
    let layout = guards::GuardedStack { guard_start: 4096, stack_start: 8192, stack_bytes: 4096 };
    let mut stack = stack::KernelStack {
        id: 1,
        generation: 1,
        layout,
        state: stack::StackState::Allocated,
    };
    stack.activate().unwrap();
    assert!(stack.retire(false, true).is_err());
    stack.retire(true, true).unwrap();
    stack.reclaim().unwrap();
}

#[test]
fn context_token_requires_generations() {
    let token = context::ContextToken { thread_id: 1, stack_generation: 0, address_space_generation: 1 };
    assert!(token.validate().is_err());
}

use omni8::process_table::{MAX_PROCESSES, ProcessError, ProcessId, ProcessState, ProcessTable};


#[test]
fn pid1_is_unique_and_address_spaces_cannot_alias() {
    let mut table = ProcessTable::new();
    let init = table.reserve_init(3, 0x400200, 0x4fff_f000).unwrap();
    assert_eq!(init.raw(), 1);
    assert_eq!(
        table.reserve_init(4, 0x400200, 0x4fff_f000),
        Err(ProcessError::InvalidState)
    );
    assert_eq!(
        table.reserve_child(init, 3, 0x500200, 0x5fff_f000),
        Err(ProcessError::DuplicateSpace)
    );
    assert_eq!(
        table.reserve_child(init, 0, 0x500200, 0x5fff_f000),
        Err(ProcessError::InvalidSpace)
    );
}

#[test]
fn multiple_processes_have_distinct_pids_spaces_and_parentage() {
    let mut table = ProcessTable::new();
    let init = table.reserve_init(3, 0x400200, 0x4fff_f000).unwrap();
    let service = table.reserve_child(init, 4, 0x500200, 0x5fff_f000).unwrap();
    let worker = table
        .reserve_child(service, 5, 0x600200, 0x6fff_f000)
        .unwrap();
    assert_eq!((init.raw(), service.raw(), worker.raw()), (1, 2, 3));
    assert_eq!(table.by_pid(service).unwrap().parent(), Some(init));
    assert_eq!(table.by_pid(worker).unwrap().parent(), Some(service));
    assert_eq!(table.process_count(), 3);
    assert_eq!(table.live_count(), 3);
}

#[test]
fn scheduler_binding_and_lifecycle_are_checked() {
    let mut table = ProcessTable::new();
    let init = table.reserve_init(3, 0x400200, 0x4fff_f000).unwrap();
    assert_eq!(table.mark_running(0x0001_0001), Err(ProcessError::NotFound));
    table.bind_thread(init, 0x0001_0001).unwrap();
    assert_eq!(
        table.bind_thread(init, 0x0001_0001),
        Err(ProcessError::InvalidState)
    );
    table.mark_running(0x0001_0001).unwrap();
    assert_eq!(
        table.by_thread(0x0001_0001).unwrap().state(),
        ProcessState::Running
    );
    table.mark_runnable(0x0001_0001).unwrap();
    assert_eq!(
        table.by_thread(0x0001_0001).unwrap().state(),
        ProcessState::Runnable
    );
    table.mark_running(0x0001_0001).unwrap();
    table.mark_blocked(0x0001_0001).unwrap();
    assert_eq!(
        table.by_thread(0x0001_0001).unwrap().state(),
        ProcessState::Blocked
    );
    table.mark_running(0x0001_0001).unwrap();
    assert_eq!(table.mark_exited(0x0001_0001, 42).unwrap(), init);
    assert_eq!(table.by_pid(init).unwrap().exit_status(), Some(42));
    assert_eq!(
        table.mark_running(0x0001_0001),
        Err(ProcessError::InvalidState)
    );
}

#[test]
fn one_scheduler_identity_cannot_be_bound_to_two_processes() {
    let mut table = ProcessTable::new();
    let init = table.reserve_init(3, 0x400200, 0x4fff_f000).unwrap();
    let child = table.reserve_child(init, 4, 0x500200, 0x5fff_f000).unwrap();
    table.bind_thread(init, 0x0001_0001).unwrap();
    assert_eq!(
        table.bind_thread(child, 0x0001_0001),
        Err(ProcessError::DuplicateThread)
    );
    assert_eq!(table.by_thread(0x0001_0001).unwrap().pid(), init);
    assert_eq!(table.by_pid(child).unwrap().state(), ProcessState::Created);
    table.bind_thread(child, 0x0001_0002).unwrap();
    assert_eq!(table.by_thread(0x0001_0002).unwrap().pid(), child);
}

#[test]
fn scheduler_exit_reconciliation_requires_a_published_thread() {
    let mut table = ProcessTable::new();
    let init = table.reserve_init(3, 0x400200, 0x4fff_f000).unwrap();
    assert_eq!(
        table.mark_exited_by_pid(init, -129),
        Err(ProcessError::InvalidState)
    );
    assert_eq!(table.by_pid(init).unwrap().state(), ProcessState::Created);
    table.bind_thread(init, 0x0001_0001).unwrap();
    assert_eq!(table.mark_exited_by_pid(init, -129), Ok(()));
    assert_eq!(table.by_pid(init).unwrap().exit_status(), Some(-129));
}

#[test]
fn resources_must_be_reclaimed_and_children_reaped_before_parent() {
    let mut table = ProcessTable::new();
    let init = table.reserve_init(3, 0x400200, 0x4fff_f000).unwrap();
    let child = table.reserve_child(init, 4, 0x500200, 0x5fff_f000).unwrap();
    table.bind_thread(init, 0x0001_0001).unwrap();
    table.bind_thread(child, 0x0001_0002).unwrap();
    table.mark_running(0x0001_0001).unwrap();
    table.mark_running(0x0001_0002).unwrap();
    table.mark_exited(0x0001_0001, 0).unwrap();
    table.mark_exited(0x0001_0002, 7).unwrap();
    assert_eq!(table.reap(init), Err(ProcessError::ResourcesOwned));
    table.mark_resources_reclaimed(init).unwrap();
    assert_eq!(table.reap(init), Err(ProcessError::HasChildren));
    table.mark_resources_reclaimed(child).unwrap();
    assert_eq!(table.reap(child).unwrap().exit_status(), Some(7));
    assert_eq!(table.reap(init).unwrap().exit_status(), Some(0));
    assert_eq!(table.process_count(), 0);
}

#[test]
fn reaped_pids_are_never_reused() {
    let mut table = ProcessTable::new();
    let init = table.reserve_init(3, 0x400200, 0x4fff_f000).unwrap();
    table.bind_thread(init, 1).unwrap();
    table.mark_running(1).unwrap();
    table.mark_exited(1, 0).unwrap();
    table.mark_resources_reclaimed(init).unwrap();
    table.reap(init).unwrap();
    let later = table.reserve_init(4, 0x500200, 0x5fff_f000);
    assert_eq!(later, Err(ProcessError::InvalidState));
    // A live parent can create another process; monotonically increasing PIDs survive reaping.
    let mut table = ProcessTable::new();
    let init = table.reserve_init(3, 0x400200, 0x4fff_f000).unwrap();
    let child = table.reserve_child(init, 4, 0x500200, 0x5fff_f000).unwrap();
    table.bind_thread(child, 2).unwrap();
    table.mark_running(2).unwrap();
    table.mark_exited(2, 0).unwrap();
    table.mark_resources_reclaimed(child).unwrap();
    table.reap(child).unwrap();
    let next = table.reserve_child(init, 5, 0x600200, 0x6fff_f000).unwrap();
    assert_eq!(next.raw(), 3);
}

#[test]
fn scheduler_identity_can_be_reused_only_after_process_reaping() {
    let mut table = ProcessTable::new();
    let init = table.reserve_init(3, 0x400200, 0x4fff_f000).unwrap();
    let child = table.reserve_child(init, 4, 0x500200, 0x5fff_f000).unwrap();
    table.bind_thread(child, 0x0001_0002).unwrap();
    table.mark_running(0x0001_0002).unwrap();
    table.mark_exited(0x0001_0002, 0).unwrap();
    table.mark_resources_reclaimed(child).unwrap();
    table.reap(child).unwrap();

    let next = table.reserve_child(init, 5, 0x600200, 0x6fff_f000).unwrap();
    assert_eq!(table.bind_thread(next, 0x0001_0002), Ok(()));
    assert_eq!(table.by_thread(0x0001_0002).unwrap().pid(), next);
}

#[test]
fn process_table_capacity_is_bounded() {
    let mut table = ProcessTable::new();
    let init = table.reserve_init(3, 0x400200, 0x4fff_f000).unwrap();
    for index in 1..MAX_PROCESSES {
        table
            .reserve_child(
                init,
                (index + 3) as u16,
                0x500000 + index as u64 * 0x1000,
                0x5fff_f000,
            )
            .unwrap();
    }
    assert_eq!(table.process_count(), MAX_PROCESSES);
    assert_eq!(
        table.reserve_child(init, 99, 0x900000, 0x9fff_f000),
        Err(ProcessError::Full)
    );
}

#[test]
fn process_ids_reject_zero() {
    assert_eq!(ProcessId::from_raw(0), None);
    assert_eq!(ProcessId::from_raw(1).unwrap().raw(), 1);
}

#[test]
fn failed_unpublished_child_reservation_rolls_back_without_reusing_pid() {
    let mut table = ProcessTable::new();
    let init = table.reserve_init(3, 0x400200, 0x4fff_f000).unwrap();
    let failed = table.reserve_child(init, 4, 0x500200, 0x5fff_f000).unwrap();
    assert_eq!(table.cancel_reservation(failed), Ok(()));
    assert_eq!(table.by_pid(failed), None);
    let next = table.reserve_child(init, 5, 0x600200, 0x6fff_f000).unwrap();
    assert_eq!(next.raw(), failed.raw() + 1);
}

#[test]
fn child_wait_is_parent_authorized_single_consumer_and_exit_gated() {
    let mut table = ProcessTable::new();
    let init = table.reserve_init(3, 0x400200, 0x4fff_f000).unwrap();
    let child = table.reserve_child(init, 4, 0x500200, 0x5fff_f000).unwrap();
    let unrelated = table.reserve_child(init, 5, 0x600200, 0x6fff_f000).unwrap();
    assert_eq!(table.claim_wait(init, child), Err(ProcessError::NotExited));
    assert_eq!(
        table.claim_wait(unrelated, child),
        Err(ProcessError::NotChild)
    );
    table.bind_thread(child, 0x0001_0002).unwrap();
    table.mark_running(0x0001_0002).unwrap();
    table.mark_exited(0x0001_0002, 7).unwrap();
    assert_eq!(table.claim_wait(init, child), Ok(7));
    assert!(table.by_pid(child).unwrap().was_waited());
    assert_eq!(
        table.claim_wait(init, child),
        Err(ProcessError::AlreadyWaited)
    );
}

#[test]
fn process_snapshot_is_a_bounded_copy() {
    let mut table = ProcessTable::new();
    let init = table.reserve_init(3, 0x400200, 0x4fff_f000).unwrap();
    let child = table.reserve_child(init, 4, 0x500200, 0x5fff_f000).unwrap();
    let snapshot = table.snapshot();
    assert_eq!(snapshot.iter().flatten().count(), 2);
    assert!(snapshot.iter().flatten().any(|r| r.pid() == child));
    assert_eq!(table.process_count(), 2);
}

#[test]
fn wait_result_is_not_consumed_until_user_copy_commits() {
    let mut table = ProcessTable::new();
    let parent = table.reserve_init(3, 0x400200, 0x4fff_f000).unwrap();
    let child = table
        .reserve_child(parent, 4, 0x500200, 0x5fff_f000)
        .unwrap();
    table.bind_thread(child, 0x0001_0002).unwrap();
    table.mark_running(0x0001_0002).unwrap();
    table.mark_exited(0x0001_0002, 23).unwrap();

    // A runtime can validate/copy the result without consuming the wait first.
    assert_eq!(table.peek_wait(parent, child), Ok(23));
    assert_eq!(table.peek_wait(parent, child), Ok(23));
    assert!(!table.by_pid(child).unwrap().was_waited());

    // Only a successful copy is followed by this commit.
    assert_eq!(table.commit_wait(parent, child), Ok(()));
    assert!(table.by_pid(child).unwrap().was_waited());
    assert_eq!(
        table.peek_wait(parent, child),
        Err(ProcessError::AlreadyWaited)
    );
    assert_eq!(
        table.commit_wait(parent, child),
        Err(ProcessError::AlreadyWaited)
    );
}

#[test]
fn failed_wait_copy_can_be_retried_without_losing_child_status() {
    let mut table = ProcessTable::new();
    let parent = table.reserve_init(3, 0x400200, 0x4fff_f000).unwrap();
    let child = table
        .reserve_child(parent, 4, 0x500200, 0x5fff_f000)
        .unwrap();
    table.bind_thread(child, 0x0001_0002).unwrap();
    table.mark_running(0x0001_0002).unwrap();
    table.mark_exited(0x0001_0002, -7).unwrap();

    // Model a failed copy_to_user: do not call commit_wait.
    assert_eq!(table.peek_wait(parent, child), Ok(-7));
    assert!(!table.by_pid(child).unwrap().was_waited());

    // A later syscall with a valid destination can still deliver the same result.
    assert_eq!(table.peek_wait(parent, child), Ok(-7));
    table.commit_wait(parent, child).unwrap();
    assert_eq!(
        table.claim_wait(parent, child),
        Err(ProcessError::AlreadyWaited)
    );
}

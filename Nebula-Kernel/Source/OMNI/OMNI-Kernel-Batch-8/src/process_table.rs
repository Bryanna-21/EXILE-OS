//! Fixed-capacity native process registry for OMNI PID 1 and its descendants.
//!
//! The registry owns process identity and lifecycle metadata. The scheduler remains the
//! authority for runnable execution and owns each thread's kernel stack and saved CPU context.
//! Address-space teardown is performed by the native runtime before a record may be reaped.

pub const MAX_PROCESSES: usize = 8;
pub const INIT_PID: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProcessId(u32);

impl ProcessId {
    pub const fn raw(self) -> u32 {
        self.0
    }

    pub const fn from_raw(raw: u32) -> Option<Self> {
        if raw == 0 { None } else { Some(Self(raw)) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessState {
    Created,
    Runnable,
    Running,
    Blocked,
    Exited,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessError {
    Full,
    Exhausted,
    InvalidSpace,
    DuplicateSpace,
    InvalidParent,
    InvalidState,
    DuplicateThread,
    NotFound,
    HasChildren,
    ResourcesOwned,
    NotChild,
    NotExited,
    AlreadyWaited,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessRecord {
    pid: ProcessId,
    parent: Option<ProcessId>,
    space: u16,
    thread: Option<u32>,
    entry: u64,
    stack_pointer: u64,
    state: ProcessState,
    exit_status: Option<i64>,
    resources_reclaimed: bool,
    waited: bool,
    orphaned: bool,
}

impl ProcessRecord {
    pub const fn pid(self) -> ProcessId {
        self.pid
    }
    pub const fn parent(self) -> Option<ProcessId> {
        self.parent
    }
    pub const fn address_space(self) -> u16 {
        self.space
    }
    pub const fn thread_id(self) -> Option<u32> {
        self.thread
    }

    /// Synthetic OMNI ABI identity bound to this process, not a canonical scheduler Handle.
    /// Canonical runtimes must resolve this value through `LegacyThreadMap` before scheduler use.
    pub const fn abi_thread_id(self) -> Option<u32> {
        self.thread
    }
    pub const fn entry(self) -> u64 {
        self.entry
    }
    pub const fn stack_pointer(self) -> u64 {
        self.stack_pointer
    }
    pub const fn state(self) -> ProcessState {
        self.state
    }
    pub const fn exit_status(self) -> Option<i64> {
        self.exit_status
    }
    pub const fn resources_reclaimed(self) -> bool {
        self.resources_reclaimed
    }
    pub const fn was_waited(self) -> bool {
        self.waited
    }
    pub const fn was_orphaned(self) -> bool {
        self.orphaned
    }
}

pub struct ProcessTable {
    slots: [Option<ProcessRecord>; MAX_PROCESSES],
    next_pid: u32,
}

impl ProcessTable {
    pub const fn new() -> Self {
        Self {
            slots: [None; MAX_PROCESSES],
            next_pid: INIT_PID,
        }
    }

    pub fn reserve_init(
        &mut self,
        space: u16,
        entry: u64,
        stack_pointer: u64,
    ) -> Result<ProcessId, ProcessError> {
        if self.slots.iter().any(Option::is_some) || self.next_pid != INIT_PID {
            return Err(ProcessError::InvalidState);
        }
        self.allocate(None, space, entry, stack_pointer)
    }

    pub fn reserve_child(
        &mut self,
        parent: ProcessId,
        space: u16,
        entry: u64,
        stack_pointer: u64,
    ) -> Result<ProcessId, ProcessError> {
        let parent_record = self.by_pid(parent).ok_or(ProcessError::InvalidParent)?;
        if parent_record.state == ProcessState::Exited {
            return Err(ProcessError::InvalidParent);
        }
        self.allocate(Some(parent), space, entry, stack_pointer)
    }

    fn allocate(
        &mut self,
        parent: Option<ProcessId>,
        space: u16,
        entry: u64,
        stack_pointer: u64,
    ) -> Result<ProcessId, ProcessError> {
        if space == 0 {
            return Err(ProcessError::InvalidSpace);
        }
        if self
            .slots
            .iter()
            .flatten()
            .any(|record| record.space == space)
        {
            return Err(ProcessError::DuplicateSpace);
        }
        let slot = self
            .slots
            .iter()
            .position(Option::is_none)
            .ok_or(ProcessError::Full)?;
        let next = self
            .next_pid
            .checked_add(1)
            .ok_or(ProcessError::Exhausted)?;
        let pid = ProcessId(self.next_pid);
        self.slots[slot] = Some(ProcessRecord {
            pid,
            parent,
            space,
            thread: None,
            entry,
            stack_pointer,
            state: ProcessState::Created,
            exit_status: None,
            resources_reclaimed: false,
            waited: false,
            orphaned: false,
        });
        self.next_pid = next;
        Ok(pid)
    }

    /// Bind the process to its synthetic OMNI ABI identity.
    ///
    /// The value is an identity-map key, never a raw canonical scheduler handle. A canonical
    /// runtime must first bind this key to the actual `Handle` in `LegacyThreadMap`.
    pub fn bind_abi_thread(
        &mut self,
        pid: ProcessId,
        abi_thread_id: u32,
    ) -> Result<(), ProcessError> {
        self.bind_thread(pid, abi_thread_id)
    }

    pub fn bind_thread(&mut self, pid: ProcessId, thread: u32) -> Result<(), ProcessError> {
        if thread == 0 {
            return Err(ProcessError::InvalidState);
        }
        let record = self.by_pid(pid).ok_or(ProcessError::NotFound)?;
        if record.state != ProcessState::Created || record.thread.is_some() {
            return Err(ProcessError::InvalidState);
        }
        if self
            .slots
            .iter()
            .flatten()
            .any(|existing| existing.pid != pid && existing.thread == Some(thread))
        {
            return Err(ProcessError::DuplicateThread);
        }
        let record = self.slot_mut(pid).ok_or(ProcessError::NotFound)?;
        record.thread = Some(thread);
        record.state = ProcessState::Runnable;
        Ok(())
    }

    /// Roll back an unpublished reservation after loading or scheduler registration fails.
    /// PID values are intentionally not reused, even when their reservation is cancelled.
    pub fn cancel_reservation(&mut self, pid: ProcessId) -> Result<(), ProcessError> {
        let record = self.by_pid(pid).ok_or(ProcessError::NotFound)?;
        if record.state != ProcessState::Created || record.thread.is_some() {
            return Err(ProcessError::InvalidState);
        }
        if self
            .slots
            .iter()
            .flatten()
            .any(|child| child.parent == Some(pid))
        {
            return Err(ProcessError::HasChildren);
        }
        let slot = self
            .slots
            .iter()
            .position(|entry| entry.is_some_and(|current| current.pid == pid))
            .ok_or(ProcessError::NotFound)?;
        self.slots[slot] = None;
        Ok(())
    }

    pub fn mark_running(&mut self, thread: u32) -> Result<(), ProcessError> {
        let record = self.by_thread_mut(thread).ok_or(ProcessError::NotFound)?;
        match record.state {
            ProcessState::Runnable | ProcessState::Blocked | ProcessState::Running => {
                record.state = ProcessState::Running;
                Ok(())
            }
            _ => Err(ProcessError::InvalidState),
        }
    }

    pub fn mark_runnable(&mut self, thread: u32) -> Result<(), ProcessError> {
        let record = self.by_thread_mut(thread).ok_or(ProcessError::NotFound)?;
        if record.state != ProcessState::Running {
            return Err(ProcessError::InvalidState);
        }
        record.state = ProcessState::Runnable;
        Ok(())
    }

    pub fn mark_blocked(&mut self, thread: u32) -> Result<(), ProcessError> {
        let record = self.by_thread_mut(thread).ok_or(ProcessError::NotFound)?;
        if record.state != ProcessState::Running {
            return Err(ProcessError::InvalidState);
        }
        record.state = ProcessState::Blocked;
        Ok(())
    }

    /// Record exit for a process addressed by its synthetic ABI identity.
    pub fn mark_exited_by_abi_thread(
        &mut self,
        abi_thread_id: u32,
        status: i64,
    ) -> Result<ProcessId, ProcessError> {
        self.mark_exited(abi_thread_id, status)
    }

    pub fn mark_exited(&mut self, thread: u32, status: i64) -> Result<ProcessId, ProcessError> {
        let record = self.by_thread_mut(thread).ok_or(ProcessError::NotFound)?;
        if record.state == ProcessState::Exited {
            return if record.exit_status == Some(status) {
                Ok(record.pid)
            } else {
                Err(ProcessError::InvalidState)
            };
        }
        record.state = ProcessState::Exited;
        record.exit_status = Some(status);
        Ok(record.pid)
    }

    /// Reconcile a scheduler-terminated thread that did not reach the ordinary exit syscall.
    pub fn mark_exited_by_pid(&mut self, pid: ProcessId, status: i64) -> Result<(), ProcessError> {
        let record = self.slot_mut(pid).ok_or(ProcessError::NotFound)?;
        if record.state == ProcessState::Exited {
            return if record.exit_status == Some(status) {
                Ok(())
            } else {
                Err(ProcessError::InvalidState)
            };
        }
        if record.thread.is_none() || record.state == ProcessState::Created {
            return Err(ProcessError::InvalidState);
        }
        record.state = ProcessState::Exited;
        record.exit_status = Some(status);
        Ok(())
    }

    pub fn mark_resources_reclaimed(&mut self, pid: ProcessId) -> Result<(), ProcessError> {
        let record = self.slot_mut(pid).ok_or(ProcessError::NotFound)?;
        if record.state != ProcessState::Exited {
            return Err(ProcessError::InvalidState);
        }
        record.resources_reclaimed = true;
        Ok(())
    }

    /// Reaping is allowed only after the runtime has released the address space and all
    /// process-owned IPC/capability resources, and every child has itself been reaped.
    pub fn reap(&mut self, pid: ProcessId) -> Result<ProcessRecord, ProcessError> {
        let record = self.by_pid(pid).ok_or(ProcessError::NotFound)?;
        if record.state != ProcessState::Exited {
            return Err(ProcessError::InvalidState);
        }
        if !record.resources_reclaimed {
            return Err(ProcessError::ResourcesOwned);
        }
        if self
            .slots
            .iter()
            .flatten()
            .any(|child| child.parent == Some(pid))
        {
            return Err(ProcessError::HasChildren);
        }
        let slot = self
            .slots
            .iter()
            .position(|entry| entry.is_some_and(|r| r.pid == pid))
            .ok_or(ProcessError::NotFound)?;
        self.slots[slot] = None;
        Ok(record)
    }

    /// Read an exited direct child's status without consuming its one wait result.
    ///
    /// The runtime must copy this value to the validated parent address space before
    /// calling `commit_wait`. A failed user copy therefore cannot consume the wait.
    pub fn peek_wait(&self, parent: ProcessId, child: ProcessId) -> Result<i64, ProcessError> {
        let record = self.by_pid(child).ok_or(ProcessError::NotFound)?;
        if record.parent != Some(parent) {
            return Err(ProcessError::NotChild);
        }
        if record.state != ProcessState::Exited {
            return Err(ProcessError::NotExited);
        }
        if record.waited {
            return Err(ProcessError::AlreadyWaited);
        }
        record.exit_status.ok_or(ProcessError::InvalidState)
    }

    /// Commit consumption after the wait status has been copied successfully.
    pub fn commit_wait(&mut self, parent: ProcessId, child: ProcessId) -> Result<(), ProcessError> {
        let record = self.slot_mut(child).ok_or(ProcessError::NotFound)?;
        if record.parent != Some(parent) {
            return Err(ProcessError::NotChild);
        }
        if record.state != ProcessState::Exited {
            return Err(ProcessError::NotExited);
        }
        if record.waited {
            return Err(ProcessError::AlreadyWaited);
        }
        if record.exit_status.is_none() {
            return Err(ProcessError::InvalidState);
        }
        record.waited = true;
        Ok(())
    }

    /// Compatibility helper for callers that do not need a fallible user copy between
    /// reading and consuming the result. Syscall paths should use peek/commit separately.
    pub fn claim_wait(&mut self, parent: ProcessId, child: ProcessId) -> Result<i64, ProcessError> {
        let status = self.peek_wait(parent, child)?;
        self.commit_wait(parent, child)?;
        Ok(status)
    }

    /// Mark direct children of an exited init process as orphaned without changing
    /// their parent identity. The kernel idle reaper can then collect them after they exit.
    pub fn mark_children_orphaned(
        &mut self,
        exited_parent: ProcessId,
    ) -> Result<usize, ProcessError> {
        let parent = self.by_pid(exited_parent).ok_or(ProcessError::NotFound)?;
        if parent.state != ProcessState::Exited {
            return Err(ProcessError::InvalidState);
        }
        let mut marked = 0;
        for record in self.slots.iter_mut().flatten() {
            if record.parent == Some(exited_parent) && !record.orphaned {
                record.orphaned = true;
                marked += 1;
            }
        }
        Ok(marked)
    }

    /// Reparent direct children of an exited process to an adopter (normally PID 1).
    /// The adopter record may itself be exiting: the kernel idle reaper remains responsible
    /// for adopted descendants while PID 1's record is being torn down.
    pub fn reparent_children(
        &mut self,
        exited_parent: ProcessId,
        adopter: ProcessId,
    ) -> Result<usize, ProcessError> {
        let parent = self.by_pid(exited_parent).ok_or(ProcessError::NotFound)?;
        if parent.state != ProcessState::Exited {
            return Err(ProcessError::InvalidState);
        }
        if self.by_pid(adopter).is_none() {
            return Err(ProcessError::InvalidParent);
        }
        if adopter == exited_parent {
            return Err(ProcessError::InvalidParent);
        }
        // Refuse adoption by a descendant: that would create a cycle in the process tree.
        let mut ancestor = Some(adopter);
        while let Some(current) = ancestor {
            if current == exited_parent {
                return Err(ProcessError::InvalidParent);
            }
            ancestor = self.by_pid(current).and_then(|record| record.parent);
        }
        let mut moved = 0;
        for record in self.slots.iter_mut().flatten() {
            if record.parent == Some(exited_parent) {
                record.parent = Some(adopter);
                record.orphaned = true;
                moved += 1;
            }
        }
        Ok(moved)
    }

    /// Count direct children, including exited children that have not yet been reaped.
    /// A parent cannot be destroyed while this count is nonzero.
    pub fn child_count(&self, parent: ProcessId) -> usize {
        self.slots
            .iter()
            .flatten()
            .filter(|record| record.parent == Some(parent))
            .count()
    }

    /// Return an exited child that was reparented to this adopter and no longer has
    /// a live parent responsible for collecting its wait result.
    pub fn first_orphaned_exited_child(&self, adopter: ProcessId) -> Option<ProcessRecord> {
        self.slots
            .iter()
            .flatten()
            .find(|record| {
                record.parent == Some(adopter)
                    && record.orphaned
                    && record.state == ProcessState::Exited
                    && record.exit_status.is_some()
            })
            .copied()
    }

    /// Return the first exited, unconsumed direct child in PID/slot order.
    /// This is the nonblocking half of wait-any; the caller still performs canonical
    /// join/block/wake before retrying when no exited child is available.
    pub fn first_exited_child(&self, parent: ProcessId) -> Option<ProcessRecord> {
        self.slots
            .iter()
            .flatten()
            .find(|record| {
                record.parent == Some(parent)
                    && record.state == ProcessState::Exited
                    && !record.waited
                    && record.exit_status.is_some()
            })
            .copied()
    }

    /// Stable copy of the bounded registry for teardown and reconciliation passes.
    pub fn snapshot(&self) -> [Option<ProcessRecord>; MAX_PROCESSES] {
        self.slots
    }

    pub fn by_pid(&self, pid: ProcessId) -> Option<ProcessRecord> {
        self.slots
            .iter()
            .flatten()
            .find(|record| record.pid == pid)
            .copied()
    }

    pub fn by_space(&self, space: u16) -> Option<ProcessRecord> {
        self.slots
            .iter()
            .flatten()
            .find(|record| record.space == space)
            .copied()
    }

    /// Find a process by its synthetic OMNI ABI identity (not a scheduler Handle).
    pub fn by_abi_thread(&self, abi_thread_id: u32) -> Option<ProcessRecord> {
        self.by_thread(abi_thread_id)
    }

    pub fn by_thread(&self, thread: u32) -> Option<ProcessRecord> {
        self.slots
            .iter()
            .flatten()
            .find(|record| record.thread == Some(thread))
            .copied()
    }

    pub fn process_count(&self) -> usize {
        self.slots.iter().filter(|slot| slot.is_some()).count()
    }

    pub fn live_count(&self) -> usize {
        self.slots
            .iter()
            .flatten()
            .filter(|record| record.state != ProcessState::Exited)
            .count()
    }

    fn slot_mut(&mut self, pid: ProcessId) -> Option<&mut ProcessRecord> {
        self.slots
            .iter_mut()
            .flatten()
            .find(|record| record.pid == pid)
    }

    fn by_thread_mut(&mut self, thread: u32) -> Option<&mut ProcessRecord> {
        self.slots
            .iter_mut()
            .flatten()
            .find(|record| record.thread == Some(thread))
    }
}

impl Default for ProcessTable {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_thread_identity_is_explicit_and_distinct_from_pid() {
        let mut table = ProcessTable::new();
        let init = table.reserve_init(3, 0x400000, 0x7fff_f000).unwrap();
        let synthetic_abi_id = 0xA501_0001;
        table.bind_abi_thread(init, synthetic_abi_id).unwrap();

        let record = table.by_pid(init).unwrap();
        assert_eq!(record.pid().raw(), INIT_PID);
        assert_eq!(record.abi_thread_id(), Some(synthetic_abi_id));
        assert_eq!(table.by_abi_thread(synthetic_abi_id).unwrap().pid(), init);
        assert_eq!(table.by_abi_thread(init.raw()), None);
    }

    #[test]
    fn exiting_parent_reparents_children_to_live_init() {
        let mut table = ProcessTable::new();
        let init = table.reserve_init(3, 0x400000, 0x7fff_f000).unwrap();
        table.bind_abi_thread(init, 3).unwrap();
        let parent = table.reserve_child(init, 4, 0x500000, 0x7fff_e000).unwrap();
        table.bind_abi_thread(parent, 0xA502_0002).unwrap();
        let child = table
            .reserve_child(parent, 5, 0x600000, 0x7fff_d000)
            .unwrap();
        table.bind_abi_thread(child, 0xA502_0003).unwrap();
        table.mark_exited_by_pid(parent, 9).unwrap();

        assert_eq!(table.reparent_children(parent, init), Ok(1));
        assert_eq!(table.child_count(parent), 0);
        assert_eq!(table.child_count(init), 2);
        assert_eq!(table.by_pid(child).unwrap().parent(), Some(init));
        assert!(table.by_pid(child).unwrap().was_orphaned());
        assert_eq!(table.first_orphaned_exited_child(init), None);
        table.mark_exited_by_pid(child, 4).unwrap();
        assert_eq!(
            table.first_orphaned_exited_child(init).unwrap().pid(),
            child
        );
        assert_eq!(table.reparent_children(parent, init), Ok(0));
    }

    #[test]
    fn reparenting_to_descendant_is_rejected_without_mutation() {
        let mut table = ProcessTable::new();
        let init = table.reserve_init(3, 0x400000, 0x7fff_f000).unwrap();
        table.bind_abi_thread(init, 3).unwrap();
        let parent = table.reserve_child(init, 4, 0x500000, 0x7fff_e000).unwrap();
        table.bind_abi_thread(parent, 0xA502_0002).unwrap();
        let child = table
            .reserve_child(parent, 5, 0x600000, 0x7fff_d000)
            .unwrap();
        table.bind_abi_thread(child, 0xA502_0003).unwrap();
        table.mark_exited_by_pid(parent, 9).unwrap();

        assert_eq!(
            table.reparent_children(parent, child),
            Err(ProcessError::InvalidParent)
        );
        assert_eq!(table.by_pid(child).unwrap().parent(), Some(parent));
    }

    #[test]
    fn exiting_init_marks_direct_children_for_idle_reaping() {
        let mut table = ProcessTable::new();
        let init = table.reserve_init(3, 0x400000, 0x7fff_f000).unwrap();
        table.bind_abi_thread(init, 3).unwrap();
        let child = table
            .reserve_child(init, 4, 0x500000, 0x7fff_e000)
            .unwrap();
        table.bind_abi_thread(child, 0xA502_0002).unwrap();

        table.mark_exited_by_pid(init, 0).unwrap();
        assert_eq!(table.mark_children_orphaned(init), Ok(1));
        assert!(table.by_pid(child).unwrap().was_orphaned());
        assert_eq!(table.first_orphaned_exited_child(init), None);
        table.mark_exited_by_pid(child, 7).unwrap();
        assert_eq!(
            table.first_orphaned_exited_child(init).unwrap().pid(),
            child
        );
    }

    #[test]
    fn exited_init_remains_the_kernel_reaper_for_late_orphan_exits() {
        let mut table = ProcessTable::new();
        let init = table.reserve_init(3, 0x400000, 0x7fff_f000).unwrap();
        table.bind_abi_thread(init, 3).unwrap();
        let parent = table.reserve_child(init, 4, 0x500000, 0x7fff_e000).unwrap();
        table.bind_abi_thread(parent, 0xA502_0002).unwrap();
        let child = table
            .reserve_child(parent, 5, 0x600000, 0x7fff_d000)
            .unwrap();
        table.bind_abi_thread(child, 0xA502_0003).unwrap();

        table.mark_exited_by_pid(init, 0).unwrap();
        table.mark_exited_by_pid(parent, 9).unwrap();
        assert_eq!(table.reparent_children(parent, init), Ok(1));
        assert_eq!(table.by_pid(child).unwrap().parent(), Some(init));
        assert!(table.by_pid(child).unwrap().was_orphaned());
    }

    #[test]
    fn child_enumeration_is_direct_and_wait_any_skips_consumed_children() {
        let mut table = ProcessTable::new();
        let init = table.reserve_init(3, 0x400000, 0x7fff_f000).unwrap();
        table.bind_abi_thread(init, 3).unwrap();
        let first = table.reserve_child(init, 4, 0x500000, 0x7fff_e000).unwrap();
        table.bind_abi_thread(first, 0xA501_0002).unwrap();
        let second = table.reserve_child(init, 5, 0x600000, 0x7fff_d000).unwrap();
        table.bind_abi_thread(second, 0xA501_0003).unwrap();
        let grandchild = table
            .reserve_child(first, 6, 0x700000, 0x7fff_c000)
            .unwrap();
        table.bind_abi_thread(grandchild, 0xA501_0004).unwrap();

        assert_eq!(table.child_count(init), 2);
        assert_eq!(table.child_count(first), 1);
        assert_eq!(table.first_exited_child(init), None);

        table.mark_exited_by_pid(first, 17).unwrap();
        assert_eq!(table.first_exited_child(init).unwrap().pid(), first);
        table.commit_wait(init, first).unwrap();
        assert_eq!(table.first_exited_child(init), None);

        table.mark_exited_by_pid(second, 23).unwrap();
        assert_eq!(table.first_exited_child(init).unwrap().pid(), second);
    }

    #[test]
    fn abi_thread_identity_rejects_duplicate_bindings() {
        let mut table = ProcessTable::new();
        let init = table.reserve_init(3, 0x400000, 0x7fff_f000).unwrap();
        table.bind_abi_thread(init, 0xA501_0001).unwrap();
        let child = table.reserve_child(init, 4, 0x500000, 0x7fff_f000).unwrap();
        assert_eq!(
            table.bind_abi_thread(child, 0xA501_0001),
            Err(ProcessError::DuplicateThread)
        );
    }
}

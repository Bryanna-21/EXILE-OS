//! K4 scheduler integration over the existing dispatcher-owned per-CPU kernels.
//!
//! This module does not create a second scheduler or thread table. `dispatch::Cluster` remains
//! the sole owner of per-CPU runqueues, generation-checked thread handles, stack ownership,
//! switch completion, and remote reschedule IPIs. K4 supplies CPU-aware placement and bounded
//! balancing operations over that authority.
//!
//! Migration is deliberately limited to Ready threads that have never run. A started thread
//! retains its live stack/context and stays pinned to its owning CPU. This adapter does not claim
//! migration of a live kernel or user process, AP process scheduling, or AP offline/recovery.

use crate::dispatch::{Cluster, ClusterError, GHandle};
use crate::kthread::{StackMemory, ThreadParams};
use crate::sched::WakeOutcome;
use crate::smp::cpu_local;
pub use crate::smp::cpu_local::CpuLocal;
pub use crate::smp::{CpuId, preempt, timer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementError {
    NoOnlineScheduler,
    Cluster(ClusterError),
}

impl From<ClusterError> for PlacementError {
    fn from(error: ClusterError) -> Self {
        Self::Cluster(error)
    }
}

/// Current online CPU mask from the authoritative SMP CPU table.
pub fn online_mask() -> u64 {
    cpu_local::online_mask()
}

fn valid_mask<const C: usize>() -> u64 {
    if C >= u64::BITS as usize {
        u64::MAX
    } else {
        (1u64 << C) - 1
    }
}

/// Create a thread on the least-loaded installed CPU in the supplied online set.
/// Ties are resolved by the dispatcher to the lowest CPU id.
pub fn create_balanced<const N: usize, M: StackMemory, const C: usize>(
    cluster: &Cluster<N, M, C>,
    online: u64,
    params: ThreadParams,
) -> Result<GHandle, PlacementError> {
    let eligible = online & valid_mask::<C>();
    let cpu = cluster
        .least_loaded(eligible)
        .ok_or(PlacementError::NoOnlineScheduler)?;
    Ok(cluster.create_on(cpu, params)?)
}

/// Perform at most `max_moves` balancing steps. The underlying dispatcher atomically locks
/// source and destination slots in address order and migrates only never-run Ready threads.
pub fn rebalance_unstarted<const N: usize, M: StackMemory, const C: usize>(
    cluster: &Cluster<N, M, C>,
    online: u64,
    max_moves: usize,
) -> Result<usize, ClusterError> {
    let eligible = online & valid_mask::<C>();
    let mut moved = 0;
    while moved < max_moves {
        if !cluster.rebalance(eligible)? {
            break;
        }
        moved += 1;
    }
    Ok(moved)
}

/// Explicit migration primitive for callers that have a reason to move a never-run thread.
pub fn migrate_unstarted<const N: usize, M: StackMemory, const C: usize>(
    cluster: &Cluster<N, M, C>,
    from: usize,
    to: usize,
) -> Result<Option<GHandle>, ClusterError> {
    cluster.migrate_unstarted(from, to)
}

/// Wake a thread by its owning CPU/handle. The dispatcher sends a remote reschedule IPI when
/// required; the target CPU alone removes the thread from its own runqueue.
pub fn wake_owned<const N: usize, M: StackMemory, const C: usize>(
    cluster: &Cluster<N, M, C>,
    thread: GHandle,
) -> Result<WakeOutcome, ClusterError> {
    cluster.wake(thread)
}

/// Load is the dispatcher's count of runnable non-idle threads (queued plus current).
pub fn cpu_load<const N: usize, M: StackMemory, const C: usize>(
    cluster: &Cluster<N, M, C>,
    cpu: usize,
) -> Option<usize> {
    cluster.load(cpu)
}

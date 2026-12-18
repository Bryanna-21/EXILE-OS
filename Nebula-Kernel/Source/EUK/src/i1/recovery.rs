//! Completes releases left pending by a failed external step. This is a privileged,
//! registry-owner operation (no holder handle required) and runs only when called.
use super::registry::ResourceRegistry;
use super::release::ReleaseSink;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecoveryReport {
    pub attempted: u16,
    pub completed: u16,
    pub still_pending: u16,
}

pub fn recover_pending<const N: usize, S: ReleaseSink>(
    registry: &mut ResourceRegistry<N>,
    sink: &mut S,
) -> RecoveryReport {
    let mut report = RecoveryReport::default();
    for i in 0..N {
        let Some(p) = registry.pending_at(i) else {
            continue;
        };
        report.attempted += 1;
        let done = sink
            .release_external(p.id, &p.descriptor, p.sharing)
            .is_ok()
            && registry.finish_release(p.id).is_ok();
        if done {
            report.completed += 1;
            registry.note_recovered();
        } else {
            report.still_pending += 1;
        }
    }
    report
}

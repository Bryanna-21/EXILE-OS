use super::{candidate::Candidate, error::H3Error, priority::Priority};
pub trait ReclaimPolicy {
    fn score(&self, candidate: &Candidate) -> u64;
    fn permits(&self, candidate: &Candidate) -> bool;
}
#[derive(Debug, Clone, Copy, Default)]
pub struct ConservativePolicy;
impl ReclaimPolicy for ConservativePolicy {
    fn score(&self, candidate: &Candidate) -> u64 {
        // Lower importance means safer to reclaim, so Background sorts first.
        let importance = (Priority::Critical as u64)
            .saturating_sub(candidate.priority as u64);
        importance.saturating_mul(1_000_000).saturating_add(
            candidate.pages.saturating_mul(100)
                .saturating_sub(candidate.cost as u64)
        )
    }
    fn permits(&self, candidate: &Candidate) -> bool {
        candidate.reclaimable && candidate.priority != Priority::Critical
    }
}
pub fn require_permitted<P: ReclaimPolicy>(policy: &P, candidate: &Candidate) -> Result<(), H3Error> {
    if policy.permits(candidate) { Ok(()) } else { Err(H3Error::NotReclaimable) }
}

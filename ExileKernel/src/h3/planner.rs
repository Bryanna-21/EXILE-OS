use super::{candidate::Candidate, error::H3Error, policy::ReclaimPolicy};
pub struct Plan<const N: usize> { pub candidates: [Option<Candidate>; N], pub len: usize }
impl<const N: usize> Plan<N> {
    pub fn new() -> Self { Self { candidates: [None; N], len: 0 } }
    pub fn push<P: ReclaimPolicy>(&mut self, policy: &P, candidate: Candidate) -> Result<(), H3Error> {
        if !policy.permits(&candidate) { return Err(H3Error::NotReclaimable); }
        if self.len == N { return Err(H3Error::Capacity); }
        let score = policy.score(&candidate);
        let mut at = self.len;
        while at > 0 {
            let previous = self.candidates[at - 1].ok_or(H3Error::InvariantViolation)?;
            if policy.score(&previous) >= score { break; }
            self.candidates[at] = Some(previous);
            at -= 1;
        }
        self.candidates[at] = Some(candidate);
        self.len += 1;
        Ok(())
    }
    pub fn iter(&self) -> impl Iterator<Item = Candidate> + '_ {
        self.candidates[..self.len].iter().filter_map(|v| *v)
    }
}
impl<const N: usize> Default for Plan<N> { fn default() -> Self { Self::new() } }

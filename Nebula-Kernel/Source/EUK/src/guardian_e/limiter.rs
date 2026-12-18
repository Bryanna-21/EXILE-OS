use super::error::{Error, Result};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenBucket {
    tokens: u32,
    capacity: u32,
    refill: u32,
    last: u64,
}
impl TokenBucket {
    pub const fn new(capacity: u32, refill: u32, now: u64) -> Self {
        Self {
            tokens: capacity,
            capacity,
            refill,
            last: now,
        }
    }
    pub fn allow(&mut self, now: u64, cost: u32) -> Result<()> {
        let elapsed = now.saturating_sub(self.last);
        let add = elapsed
            .saturating_mul(self.refill as u64)
            .min(u32::MAX as u64) as u32;
        self.tokens = self.tokens.saturating_add(add).min(self.capacity);
        self.last = now;
        if cost > self.tokens {
            return Err(Error::RateLimited);
        }
        self.tokens -= cost;
        Ok(())
    }
}

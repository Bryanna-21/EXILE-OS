#[derive(Debug, Clone, Copy, Default)]
pub struct RateLimiter {
    next_allowed_at: Option<u64>,
}
impl RateLimiter {
    pub const fn new() -> Self {
        Self {
            next_allowed_at: None,
        }
    }
    pub fn permits(&self, now: u64) -> bool {
        self.next_allowed_at.map_or(true, |next| now >= next)
    }
    pub fn record(&mut self, now: u64, cooldown: u64) {
        self.next_allowed_at = Some(now.saturating_add(cooldown));
    }
    pub fn reset(&mut self) {
        self.next_allowed_at = None;
    }
    pub const fn next_allowed_at(&self) -> Option<u64> {
        self.next_allowed_at
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct H3Config {
    pub max_retries: u8,
    pub queue_capacity: usize,
    pub elevated_free_percent: u8,
    pub high_free_percent: u8,
    pub critical_free_percent: u8,
}
impl H3Config {
    pub const fn conservative() -> Self {
        Self { max_retries: 2, queue_capacity: 16,
            elevated_free_percent: 25, high_free_percent: 12,
            critical_free_percent: 5 }
    }
    pub fn validate(self) -> bool {
        self.max_retries > 0 && self.queue_capacity > 0
            && self.critical_free_percent <= self.high_free_percent
            && self.high_free_percent <= self.elevated_free_percent
            && self.elevated_free_percent <= 100
    }
}
impl Default for H3Config { fn default() -> Self { Self::conservative() } }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Accounting {
    pub requests: u64, pub successes: u64, pub failures: u64,
    pub pages_relinquished: u64, pub pages_deferred: u64,
}
impl Accounting {
    pub fn request(&mut self) { self.requests = self.requests.saturating_add(1); }
    pub fn success(&mut self, pages: u64) {
        self.successes = self.successes.saturating_add(1);
        self.pages_relinquished = self.pages_relinquished.saturating_add(pages);
    }
    pub fn failure(&mut self) { self.failures = self.failures.saturating_add(1); }
    pub fn deferred(&mut self, pages: u64) { self.pages_deferred = self.pages_deferred.saturating_add(pages); }
}

use super::route::RouteState;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finding {
    EmptyLiveSlot,
    InvalidGeneration,
    DuplicateVector,
    InvalidState,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Audit {
    pub routes: usize,
    pub active: usize,
    pub findings: [Option<Finding>; 16],
    pub finding_count: usize,
}
impl Audit {
    pub const fn clean(routes: usize, active: usize) -> Self {
        Self {
            routes,
            active,
            findings: [None; 16],
            finding_count: 0,
        }
    }
    pub const fn is_clean(&self) -> bool {
        self.finding_count == 0
    }
    pub fn record(&mut self, finding: Finding) {
        if self.finding_count < self.findings.len() {
            self.findings[self.finding_count] = Some(finding);
            self.finding_count += 1;
        }
    }
    pub fn state_is_valid(s: RouteState) -> bool {
        matches!(
            s,
            RouteState::Planned | RouteState::Active | RouteState::Failed | RouteState::Removed
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkAction {
    Allow,
    Drop,
    Reject,
    RateLimit,
    TemporaryQuarantine,
    AdminReview,
}
pub const fn response(authorized: bool, abuse: bool, critical: bool) -> NetworkAction {
    if !authorized {
        NetworkAction::Drop
    } else if critical {
        NetworkAction::AdminReview
    } else if abuse {
        NetworkAction::RateLimit
    } else {
        NetworkAction::Allow
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Suspicion {
    Normal,
    Elevated,
    High,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Response {
    Observe,
    RestrictNewRequests,
    RequestAdministratorReview,
}
pub const fn classify(d: u32, i: u32, s: u32) -> Suspicion {
    if d >= 32 || i >= 16 || s >= 8 {
        Suspicion::High
    } else if d >= 8 || i >= 4 || s >= 3 {
        Suspicion::Elevated
    } else {
        Suspicion::Normal
    }
}
pub const fn recommendation(s: Suspicion) -> Response {
    match s {
        Suspicion::Normal => Response::Observe,
        Suspicion::Elevated => Response::RestrictNewRequests,
        Suspicion::High => Response::RequestAdministratorReview,
    }
}

use super::{ids::Generation, policy::Policy};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Staged {
    pub base: Generation,
    pub next: Generation,
    pub policy: Policy,
}

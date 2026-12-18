use super::{
    error::{Error, Result},
    packet::PacketView,
    policy::{Action, Direction, Rule},
};
pub const RULE_CAPACITY: usize = 64;
#[derive(Clone, Copy)]
pub struct Firewall {
    rules: [Option<Rule>; RULE_CAPACITY],
    len: usize,
    default: Action,
    generation: u64,
}
impl Firewall {
    pub const fn new() -> Self {
        Self {
            rules: [None; RULE_CAPACITY],
            len: 0,
            default: Action::Deny,
            generation: 1,
        }
    }
    pub fn evaluate(&self, d: Direction, p: PacketView, i: u16) -> Action {
        for r in self.rules[..self.len].iter().flatten() {
            if r.matches(d, p, i) {
                return r.action;
            }
        }
        self.default
    }
    pub fn replace(&mut self, rs: &[Rule], default: Action) -> Result<()> {
        if rs.len() > RULE_CAPACITY {
            return Err(Error::TableFull);
        }
        let mut next = [None; RULE_CAPACITY];
        for (i, r) in rs.iter().enumerate() {
            next[i] = Some(*r)
        }
        let g = self.generation.checked_add(1).ok_or(Error::InvalidState)?;
        self.rules = next;
        self.len = rs.len();
        self.default = default;
        self.generation = g;
        Ok(())
    }
    pub const fn generation(&self) -> u64 {
        self.generation
    }
}
impl Default for Firewall {
    fn default() -> Self {
        Self::new()
    }
}

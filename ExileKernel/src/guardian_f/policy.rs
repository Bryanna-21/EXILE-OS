use super::error::{Error, Result};
pub const POLICY_CAPACITY: usize = 32;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlRule {
    pub subsystem: u8,
    pub operation: u16,
    pub allow: bool,
    pub subject: u64,
}
#[derive(Clone, Copy)]
pub struct PolicyStore {
    rules: [Option<ControlRule>; POLICY_CAPACITY],
    len: usize,
    version: u64,
    locked: bool,
}
impl PolicyStore {
    pub const fn new() -> Self {
        Self {
            rules: [None; POLICY_CAPACITY],
            len: 0,
            version: 1,
            locked: false,
        }
    }
    pub const fn version(&self) -> u64 {
        self.version
    }
    pub fn evaluate(&self, sub: u8, op: u16, subject: u64) -> bool {
        self.rules[..self.len]
            .iter()
            .flatten()
            .find(|r| {
                r.subsystem == sub && r.operation == op && (r.subject == 0 || r.subject == subject)
            })
            .map_or(false, |r| r.allow)
    }
    pub fn replace(
        &mut self,
        expected: u64,
        rules: &[ControlRule],
        authorized: bool,
    ) -> Result<u64> {
        if !authorized {
            return Err(Error::Unauthorized);
        }
        if self.locked {
            return Err(Error::Locked);
        }
        if expected != self.version {
            return Err(Error::StaleVersion);
        }
        if rules.len() > POLICY_CAPACITY
            || rules.iter().any(|r| r.subsystem == 0 || r.operation == 0)
        {
            return Err(Error::InvalidPolicy);
        }
        let mut next = [None; POLICY_CAPACITY];
        for (i, r) in rules.iter().enumerate() {
            next[i] = Some(*r)
        }
        let v = self
            .version
            .checked_add(1)
            .ok_or(Error::SequenceExhausted)?;
        self.rules = next;
        self.len = rules.len();
        self.version = v;
        Ok(v)
    }
    pub fn lock(&mut self) {
        self.locked = true
    }
}
impl Default for PolicyStore {
    fn default() -> Self {
        Self::new()
    }
}

use super::{
    error::{Error, Result},
    rule::Rule,
};
pub const MAX_RULES: usize = 32;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    rules: [Option<Rule>; MAX_RULES],
    len: usize,
}
impl Policy {
    pub const fn new() -> Self {
        Self {
            rules: [None; MAX_RULES],
            len: 0,
        }
    }
    pub const fn len(&self) -> usize {
        self.len
    }
    pub fn add(&mut self, r: Rule) -> Result<()> {
        for x in self.rules.iter().flatten() {
            if x.same(r) {
                return Err(Error::Duplicate);
            }
        }
        if self.len == MAX_RULES {
            return Err(Error::Full);
        }
        self.rules[self.len] = Some(r);
        self.len += 1;
        Ok(())
    }
    pub fn get(&self, i: usize) -> Option<Rule> {
        if i < self.len { self.rules[i] } else { None }
    }
}
impl Default for Policy {
    fn default() -> Self {
        Self::new()
    }
}

use super::{
    error::{Error, Result},
    ids::Generation,
    policy::Policy,
    update::Staged,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Store {
    policy: Policy,
    generation: Generation,
}
impl Store {
    pub const fn new(policy: Policy) -> Self {
        Self {
            policy,
            generation: Generation(0),
        }
    }
    pub const fn policy(&self) -> &Policy {
        &self.policy
    }
    pub const fn generation(&self) -> Generation {
        self.generation
    }
    pub fn stage(&self, p: Policy) -> Result<Staged> {
        let next = self.generation.next().ok_or(Error::Generation)?;
        Ok(Staged {
            base: self.generation,
            next,
            policy: p,
        })
    }
    pub fn commit(&mut self, s: Staged) -> Result<()> {
        if s.base != self.generation {
            return Err(Error::Stale);
        }
        self.policy = s.policy;
        self.generation = s.next;
        Ok(())
    }
}

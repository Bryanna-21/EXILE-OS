use crate::k2::error::K2Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContextToken {
    pub thread_id: u32,
    pub stack_generation: u32,
    pub address_space_generation: u64,
}

impl ContextToken {
    pub fn validate(self) -> Result<(), K2Error> {
        if self.thread_id == 0 || self.stack_generation == 0 || self.address_space_generation == 0 {
            Err(K2Error::Ownership)
        } else {
            Ok(())
        }
    }
}

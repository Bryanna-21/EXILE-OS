use super::error::{Error, Result};
macro_rules! id {
    ($n:ident) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct $n(u32);
        impl $n {
            pub const fn new(v: u32) -> Result<Self> {
                if v == 0 {
                    Err(Error::InvalidId)
                } else {
                    Ok(Self(v))
                }
            }
            pub const fn get(self) -> u32 {
                self.0
            }
        }
    };
}
id!(SubjectId);
id!(ResourceId);
id!(OperationId);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Generation(pub u64);
impl Generation {
    pub const fn next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(v) => Some(Self(v)),
            None => None,
        }
    }
}

use crate::k2::error::K2Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IrqRoute {
    pub vector: u8,
    pub source: u16,
    pub generation: u32,
}

pub fn validate_route(route: IrqRoute) -> Result<(), K2Error> {
    if route.vector < 32 || route.generation == 0 {
        Err(K2Error::InvalidRange)
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Completion {
    pub acknowledged: bool,
}

impl Completion {
    pub fn validate(self) -> Result<(), K2Error> {
        if self.acknowledged { Ok(()) } else { Err(K2Error::Backend) }
    }
}

//! G3 may inspect and reserve metadata, but it cannot activate hardware.
use super::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    ReadConfig,
    DecodeCapability,
    ReserveResource,
    PlanInterrupt,
    BindMetadata,
    WriteConfig,
    EnableBusMaster,
    MapMmio,
    PortIo,
    ProgramMsi,
    StartDriver,
    SubmitDma,
}

pub const fn authorize(operation: Operation) -> Result<()> {
    match operation {
        Operation::ReadConfig
        | Operation::DecodeCapability
        | Operation::ReserveResource
        | Operation::PlanInterrupt
        | Operation::BindMetadata => Ok(()),
        _ => Err(Error::PolicyDenied),
    }
}

pub const fn bus_master_permitted() -> bool {
    false
}

pub const fn device_start_permitted() -> bool {
    false
}

//! Turns the raw trap state into a [`Diagnosis`]. Pure; no hardware access.
use super::cause::{classify_double_fault, classify_page_fault, Cause};
use super::pf_error::PfError;
use super::region::{Region, RegionMap};
use super::Error;

pub const VEC_DF: u8 = 8;
pub const VEC_GP: u8 = 13;
pub const VEC_PF: u8 = 14;

/// What the dispatcher knows. `cr2` is only meaningful for vectors 8 and 14; the caller reads it
/// for those two vectors and passes 0 otherwise.
#[derive(Debug, Clone, Copy)]
pub struct FaultInput {
    pub vector: u8,
    pub error_code: u64,
    pub cr2: u64,
    pub rip: u64,
    pub rsp: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Diagnosis {
    pub vector: u8,
    pub error_code: u64,
    pub cr2: u64,
    pub rip: u64,
    pub rsp: u64,
    pub cause: Cause,
    /// Region of the faulting data address (CR2), when the vector defines one.
    pub address_region: Option<Region>,
    /// Region the faulting instruction lives in.
    pub rip_region: Region,
}

pub fn diagnose(map: &RegionMap, input: FaultInput) -> Result<Diagnosis, Error> {
    let (cause, address_region) = match input.vector {
        VEC_PF => {
            let err = PfError::decode(input.error_code)?;
            (
                classify_page_fault(map, err, input.cr2, input.rsp),
                Some(map.classify(input.cr2)),
            )
        }
        VEC_DF => (
            classify_double_fault(map, input.cr2, input.rsp),
            Some(map.classify(input.cr2)),
        ),
        VEC_GP => (Cause::GeneralProtection, None),
        _ => (Cause::Other, None),
    };
    Ok(Diagnosis {
        vector: input.vector,
        error_code: input.error_code,
        cr2: if address_region.is_some() { input.cr2 } else { 0 },
        rip: input.rip,
        rsp: input.rsp,
        cause,
        address_region,
        rip_region: map.classify(input.rip),
    })
}

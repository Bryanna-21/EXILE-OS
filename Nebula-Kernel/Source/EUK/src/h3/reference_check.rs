use super::{error::H3Error, record::AllocationRecord};
pub fn verify(record: &AllocationRecord) -> Result<(), H3Error> {
    if record.references != 0 { Err(H3Error::Referenced) } else { Ok(()) }
}

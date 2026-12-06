use super::{error::H3Error, record::AllocationRecord};
pub fn verify(record: &AllocationRecord) -> Result<(), H3Error> {
    if record.pins != 0 { Err(H3Error::Pinned) } else { Ok(()) }
}

use super::{error::Result, g3_adapter::G3VectorPool, vector_set::VectorSet};
/// Each G3 lease is recorded immediately; the caller retains partial results for rollback.
pub fn allocate<const V: usize>(
    pool: &mut G3VectorPool<V>,
    holder: u32,
    count: u8,
    set: &mut VectorSet,
) -> Result<()> {
    for _ in 0..count {
        let lease = pool.allocate(holder)?;
        if let Err(error) = set.push(lease) {
            pool.release(lease)?;
            return Err(error);
        }
    }
    Ok(())
}

use super::{
    error::{J1Error, Result},
    g3_adapter::G3VectorPool,
    vector_set::VectorSet,
};
/// Successfully released leases are removed; failures remain as explicit recovery obligations.
pub fn release_vectors<const V: usize>(
    pool: &mut G3VectorPool<V>,
    set: &mut VectorSet,
) -> Result<()> {
    let mut failed = false;
    for index in (0..super::MAX_VECTORS_PER_REQUEST).rev() {
        if let Some(lease) = set.slots[index] {
            match pool.release(lease) {
                Ok(()) => {
                    set.remove_index(index);
                }
                Err(_) => failed = true,
            }
        }
    }
    if failed {
        Err(J1Error::RecoveryRequired)
    } else {
        Ok(())
    }
}

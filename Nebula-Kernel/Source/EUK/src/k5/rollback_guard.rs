//! Anti-rollback admission over a platform-provided durable monotonic store.
use super::{enforce_monotonic_version, AntiRollbackError, FloorReceipt, MonotonicFloorStore};
use super::boot_auth::AuthenticatedImage;

pub fn admit_authenticated_image<S: MonotonicFloorStore>(
    store: &mut S, image: &AuthenticatedImage,
) -> Result<FloorReceipt, AntiRollbackError> {
    // The receipt can only be constructed by boot_auth::authenticate_image.
    enforce_monotonic_version(store, image.version())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{FloorStoreError, MonotonicFloorStore};
    struct Store(u64);
    impl MonotonicFloorStore for Store {
        fn read_floor(&self)->Result<u64,FloorStoreError>{Ok(self.0)}
        fn compare_and_advance(&mut self,old:u64,new:u64)->Result<(),FloorStoreError>{if self.0!=old{return Err(FloorStoreError::Conflict)} self.0=new;Ok(())}
    }
    #[test]
    fn only_authenticated_receipt_enters_rollback_gate() {
        // Compile-time API shape: this function accepts AuthenticatedImage, not caller booleans.
        fn gate<S:MonotonicFloorStore>(s:&mut S,i:&AuthenticatedImage)->Result<FloorReceipt,AntiRollbackError>{admit_authenticated_image(s,i)}
        let _ = gate::<Store>;
    }
}

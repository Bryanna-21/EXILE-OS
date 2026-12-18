//! Guard-page enforcement (U2): guard pages are verified UNMAPPED in the built tables.
use super::table_walk::translate;
use super::Error;
use crate::d5_address_space::PhysMem;
use crate::virt_addr::VirtRange;

/// Every page of every guard span must be not-present in the hierarchy rooted at `root`.
/// A present translation (4 KiB or inside a huge page) is `GuardMapped`; table corruption is
/// propagated rather than treated as "unmapped".
pub fn verify_unmapped<M: PhysMem, I: IntoIterator<Item = VirtRange>>(
    mem: &M,
    root: u64,
    guards: I,
) -> Result<u64, Error> {
    let mut pages = 0u64;
    for g in guards {
        let mut va = g.start().get();
        while va < g.end().get() {
            match translate(mem, root, va) {
                Err(Error::NotMapped) => {}
                Ok(_) => return Err(Error::GuardMapped),
                Err(e) => return Err(e),
            }
            va += super::ranges::PAGE;
            pages += 1;
        }
    }
    Ok(pages)
}

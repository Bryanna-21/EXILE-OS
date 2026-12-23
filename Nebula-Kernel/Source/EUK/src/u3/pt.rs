//! Private page-table helpers for U3: unmap one 4 KiB leaf inside a U2 transaction and prove
//! the state of a page with the read-only U2 walker. Nothing here is exported from `u3`.
use crate::d5_address_space::{FrameAlloc, PhysMem};
use crate::u2::Error;
use crate::u2::mapping_transaction::Txn;
use crate::u2::table_walk::{ADDR_MASK, P, PS, index, translate};

/// Physical address of the PT covering `va`, or `None` if any upper level is not present.
fn pt_of<M: PhysMem>(mem: &M, root: u64, va: u64) -> Result<Option<u64>, Error> {
    let mut t = root;
    for level in [3u32, 2, 1] {
        let address = crate::nebula_memory_contract::PhysAddr::new(t + 8 * index(va, level))?;
        let e = mem.read_u64(address)?;
        if e & P == 0 {
            return Ok(None);
        }
        if e & PS != 0 {
            return Err(Error::HugePage);
        }
        t = e & ADDR_MASK;
    }
    Ok(Some(t))
}

/// Clears the leaf for `va`, which must currently map `expect_phys`. Journalled by the `Txn`.
pub fn unmap_page<M: PhysMem, F: FrameAlloc, const T: usize, const J: usize>(
    txn: &mut Txn<'_, M, F, T, J>,
    root: u64,
    va: u64,
    expect_phys: u64,
) -> Result<(), Error> {
    let pt = pt_of(&*txn.mem, root, va)?.ok_or(Error::NotMapped)?;
    let ea = pt + 8 * index(va, 0);
    let e = txn.read(ea)?;
    if e & P == 0 {
        return Err(Error::NotMapped);
    }
    if e & ADDR_MASK != expect_phys {
        return Err(Error::Mismatch);
    }
    txn.write_entry(ea, 0)
}

/// True if no translation exists for `va` (any level not present).
pub fn is_unmapped<M: PhysMem>(mem: &M, root: u64, va: u64) -> Result<bool, Error> {
    match translate(mem, root, va) {
        Ok(_) => Ok(false),
        Err(Error::NotMapped) => Ok(true),
        Err(e) => Err(e),
    }
}

/// True if `va` maps exactly `phys` as a supervisor, writable, non-executable 4 KiB page.
pub fn is_kernel_data_page<M: PhysMem>(
    mem: &M,
    root: u64,
    va: u64,
    phys: u64,
) -> Result<bool, Error> {
    let l = translate(mem, root, va)?;
    Ok(l.phys == phys && l.page_size == 4096 && l.writable && l.nx && !l.any_user)
}

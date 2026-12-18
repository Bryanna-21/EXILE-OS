//! Validation of the 256-entry exception handler table: structure (pure) and executability in
//! the live tables (read-only walk).
use super::Error;
use crate::d5_address_space::PhysMem;
use crate::u2::table_walk::translate;

pub const VECTORS: usize = 256;
const PAGE: u64 = 4096;

/// Every entry must be non-zero and inside `[text_start, text_end)`; a stub outside text could
/// never be reached through a valid executable mapping.
pub fn validate_table(table: &[u64], text_start: u64, text_end: u64) -> Result<(), Error> {
    if table.len() != VECTORS || text_start >= text_end {
        return Err(Error::HandlerTable);
    }
    for h in table {
        if *h == 0 {
            return Err(Error::HandlerTable);
        }
        if *h < text_start || *h >= text_end {
            return Err(Error::HandlerOutsideText);
        }
    }
    Ok(())
}

/// Every distinct handler page must be mapped supervisor, executable and NOT writable (W^X).
pub fn verify_executable<M: PhysMem>(mem: &M, root: u64, table: &[u64]) -> Result<u64, Error> {
    let mut checked = 0u64;
    let mut last_page = u64::MAX;
    for h in table {
        let page = *h & !(PAGE - 1);
        if page == last_page {
            continue;
        }
        let leaf = translate(mem, root, page)?;
        if leaf.nx || leaf.writable || leaf.any_user {
            return Err(Error::BadPermissions);
        }
        last_page = page;
        checked += 1;
    }
    Ok(checked)
}

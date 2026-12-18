//! Region hashing: content digest and the region-bound measurement digest.
//! SPDX-License-Identifier: Apache-2.0
//!
//! A2 reuses A1's SHA-256 (`guardian::boot::digest::sha256`) and does not add
//! a second implementation. The A1 primitive is one-shot, so a region must be
//! presented as one contiguous slice (see `measurement::MemoryView`).
//!
//! A region measurement is two-level:
//!   content = SHA-256(region bytes)
//!   binding = SHA-256(DOMAIN || id || kind || perms || start || len || content)
//! The binding stops identical bytes in two different regions (or with
//! different permissions or location) from sharing a baseline value.

use super::error::{A2Error, Result};
use super::region::RegionSpec;
use super::types::Digest256;
use crate::guardian::boot::digest::sha256;

/// Domain-separation tag for the binding digest.
pub const BINDING_DOMAIN: &[u8; 16] = b"EUK-A2-REGION-V1";
/// 16 domain + 4 id + 1 kind + 1 perms + 8 start + 8 len + 32 content.
pub const BINDING_INPUT_LEN: usize = 70;

pub fn content_digest(bytes: &[u8]) -> Result<Digest256> {
    sha256(bytes)
        .map(Digest256)
        .map_err(|_| A2Error::MeasurementFailed)
}

fn put(buf: &mut [u8; BINDING_INPUT_LEN], off: &mut usize, src: &[u8]) -> Result<()> {
    let end = off
        .checked_add(src.len())
        .ok_or(A2Error::MeasurementFailed)?;
    buf.get_mut(*off..end)
        .ok_or(A2Error::MeasurementFailed)?
        .copy_from_slice(src);
    *off = end;
    Ok(())
}

pub fn binding_digest(spec: &RegionSpec, content: &Digest256) -> Result<Digest256> {
    let mut buf = [0u8; BINDING_INPUT_LEN];
    let mut off = 0usize;
    put(&mut buf, &mut off, BINDING_DOMAIN)?;
    put(&mut buf, &mut off, &spec.id().get().to_le_bytes())?;
    put(&mut buf, &mut off, &[spec.kind().id()])?;
    put(&mut buf, &mut off, &[spec.permissions().bits()])?;
    put(&mut buf, &mut off, &spec.boundary().start().to_le_bytes())?;
    put(&mut buf, &mut off, &spec.boundary().len().to_le_bytes())?;
    put(&mut buf, &mut off, content.as_bytes())?;
    if off != BINDING_INPUT_LEN {
        return Err(A2Error::MeasurementFailed);
    }
    sha256(&buf)
        .map(Digest256)
        .map_err(|_| A2Error::MeasurementFailed)
}

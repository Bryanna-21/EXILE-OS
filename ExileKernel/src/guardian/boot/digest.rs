//! Digest interface and the one implemented algorithm (SHA-256).
//! SPDX-License-Identifier: Apache-2.0
//!
//! A digest is an INTEGRITY MEASUREMENT. It does not prove authenticity: anyone
//! can compute the digest of a malicious image. Authenticity comes only from a
//! signature check against a trusted key (see `signature.rs`).
//!
//! SHA-256 is implemented here from FIPS 180-4. It is a standard algorithm, not a
//! new primitive, and is checked by NIST known-answer vectors in `tests.rs`, but
//! this in-tree implementation has NOT been independently audited. SHA-384 and
//! SHA-512 have identifiers (so configurations cannot be ambiguous) but no
//! implementation: selecting them fails closed with `UnsupportedAlgorithm`.

use super::error::{BootTrustError, Result};

/// Largest digest A1 handles (SHA-512 width).
pub const MAX_DIGEST_LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum DigestAlgorithm {
    Sha256 = 1,
    Sha384 = 2,
    Sha512 = 3,
}

impl DigestAlgorithm {
    /// Strict identifier decoding; unknown ids are rejected.
    pub const fn from_id(id: u8) -> Result<Self> {
        match id {
            1 => Ok(Self::Sha256),
            2 => Ok(Self::Sha384),
            3 => Ok(Self::Sha512),
            _ => Err(BootTrustError::UnsupportedAlgorithm),
        }
    }

    pub const fn id(self) -> u8 {
        self as u8
    }

    pub const fn digest_len(self) -> usize {
        match self {
            Self::Sha256 => 32,
            Self::Sha384 => 48,
            Self::Sha512 => 64,
        }
    }

    /// Does this build contain a real implementation?
    pub const fn is_implemented(self) -> bool {
        matches!(self, Self::Sha256)
    }

    /// Bit used in configuration bit-sets.
    pub(super) const fn bit(self) -> u8 {
        1u8 << (self as u8 - 1)
    }
}

/// A fixed-width digest value tagged with its algorithm.
#[derive(Debug, Clone, Copy)]
pub struct Digest {
    alg: DigestAlgorithm,
    bytes: [u8; MAX_DIGEST_LEN],
}

impl Digest {
    /// Builds a digest from raw bytes. The length must equal the algorithm's
    /// digest length exactly; anything else is rejected.
    pub fn from_slice(alg: DigestAlgorithm, data: &[u8]) -> Result<Self> {
        if data.len() != alg.digest_len() {
            return Err(BootTrustError::InvalidDigest);
        }
        let mut bytes = [0u8; MAX_DIGEST_LEN];
        let dst = bytes
            .get_mut(..data.len())
            .ok_or(BootTrustError::InvalidDigest)?;
        dst.copy_from_slice(data);
        Ok(Self { alg, bytes })
    }

    pub fn algorithm(&self) -> DigestAlgorithm {
        self.alg
    }

    pub fn as_bytes(&self) -> &[u8] {
        // digest_len() <= MAX_DIGEST_LEN for every variant.
        self.bytes.get(..self.alg.digest_len()).unwrap_or(&[])
    }

    /// Constant-time equality: algorithms must match, then every byte of the
    /// fixed-length digest is folded into one accumulator without early exit.
    pub fn ct_eq(&self, other: &Digest) -> bool {
        if self.alg != other.alg {
            return false;
        }
        ct_eq_bytes(self.as_bytes(), other.as_bytes())
    }
}

/// Constant-time comparison of equal-length byte strings. Different lengths
/// compare unequal (the length is public, the contents are not leaked).
pub fn ct_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut acc: u8 = 0;
    for (x, y) in a.iter().zip(b.iter()) {
        acc |= x ^ y;
    }
    core::hint::black_box(acc) == 0
}

/// Source of digests. Production code uses `BuiltinDigest`; the verifier is
/// generic over this trait so that unsupported algorithms fail closed.
pub trait DigestProvider {
    fn supports(&self, alg: DigestAlgorithm) -> bool;
    fn compute(&self, alg: DigestAlgorithm, data: &[u8]) -> Result<Digest>;
}

/// The in-tree provider: SHA-256 only.
#[derive(Debug, Clone, Copy, Default)]
pub struct BuiltinDigest;

impl DigestProvider for BuiltinDigest {
    fn supports(&self, alg: DigestAlgorithm) -> bool {
        alg == DigestAlgorithm::Sha256
    }

    fn compute(&self, alg: DigestAlgorithm, data: &[u8]) -> Result<Digest> {
        match alg {
            DigestAlgorithm::Sha256 => {
                let out = sha256(data)?;
                Digest::from_slice(DigestAlgorithm::Sha256, &out)
            }
            DigestAlgorithm::Sha384 | DigestAlgorithm::Sha512 => {
                Err(BootTrustError::UnsupportedAlgorithm)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// SHA-256 (FIPS 180-4). The word operations below use wrapping arithmetic on
// 32-bit words because the specification defines addition modulo 2^32. That is
// the only place in A1 where wrapping arithmetic is intentional; it never
// touches addresses or sizes.
// ---------------------------------------------------------------------------

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (i, chunk) in block.chunks_exact(4).enumerate() {
        w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    let add = [a, b, c, d, e, f, g, h];
    for (s, v) in state.iter_mut().zip(add.iter()) {
        *s = s.wrapping_add(*v);
    }
}

/// One-shot SHA-256. Returns an error only if the message bit-length does not
/// fit in 64 bits (unreachable for real slices, but handled, not assumed).
pub fn sha256(data: &[u8]) -> Result<[u8; 32]> {
    let bit_len = (data.len() as u64)
        .checked_mul(8)
        .ok_or(BootTrustError::AddressOverflow)?;
    let mut state = H0;

    let mut blocks = data.chunks_exact(64);
    for chunk in blocks.by_ref() {
        let mut block = [0u8; 64];
        block.copy_from_slice(chunk);
        compress(&mut state, &block);
    }
    let rem = blocks.remainder();

    // Padding: 0x80, zeros, then the 64-bit big-endian bit length.
    let mut tail = [0u8; 128];
    tail[..rem.len()].copy_from_slice(rem);
    tail[rem.len()] = 0x80;
    // rem.len() < 64. If rem.len() + 1 + 8 <= 64 one block suffices, else two.
    let total = if rem.len() < 56 { 64 } else { 128 };
    tail[total - 8..total].copy_from_slice(&bit_len.to_be_bytes());
    for chunk in tail[..total].chunks_exact(64) {
        let mut block = [0u8; 64];
        block.copy_from_slice(chunk);
        compress(&mut state, &block);
    }

    let mut out = [0u8; 32];
    for (dst, word) in out.chunks_exact_mut(4).zip(state.iter()) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    Ok(out)
}

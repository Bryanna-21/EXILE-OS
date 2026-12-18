//! Cross-ABI check: BootInfo objects built by the C loader (loader_core.c) must receive the same
//! verdict from the kernel's own Rust validators (bootinfo.rs, boot_foundation.rs). The loader test
//! binary writes the blobs and a manifest; this test is compiled by scripts/test_u1.py against the
//! real kernel modules. Environment: EUK_BLOB_DIR.
#![allow(dead_code)]
use crate::bootinfo::MemRegion;
use crate::memmap_norm::{Interval, MAX_OUT};
use crate::uefi_boot::{PhysRead, read_handoff};

const BASE: u64 = 0x2000_0000;
struct Blob(Vec<u8>);
impl PhysRead for Blob {
    fn read(&self, addr: u64, dst: &mut [u8]) -> Result<(), ()> {
        let s = addr.checked_sub(BASE).ok_or(())? as usize;
        dst.copy_from_slice(self.0.get(s..s.checked_add(dst.len()).ok_or(())?).ok_or(())?);
        Ok(())
    }
}

#[test]
fn c_built_bootinfo_gets_the_same_verdict_from_the_rust_validators() {
    let dir = std::env::var("EUK_BLOB_DIR").expect("EUK_BLOB_DIR");
    let manifest = std::fs::read_to_string(format!("{dir}/manifest.txt")).unwrap();
    let mut checked = 0;
    let mut valid = 0;
    for line in manifest.lines() {
        let mut it = line.split_whitespace();
        let (file, verdict, nregions) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
        let nregions: usize = nregions.parse().unwrap();
        let mut bytes = std::fs::read(format!("{dir}/{file}")).unwrap();
        let info = crate::uefi_boot::decode_boot_info(bytes[..88].try_into().unwrap());
        let rust = info.validate();
        let name = match &rust {
            Ok(()) => "Ok".to_string(),
            Err(e) => format!("{e:?}").split('(').next().unwrap().to_string(),
        };
        assert_eq!(name, verdict, "{file}: Rust says {name}, C says {verdict}");
        checked += 1;
        if verdict == "Ok" {
            valid += 1;
            // Full path: relocate the blob to a physical base, then read it through the kernel's
            // adapter and run the foundation boundary (ABI + regions + normalization + audit).
            bytes[24..32].copy_from_slice(&(BASE + 0x1000).to_le_bytes());
            let mut regions = [MemRegion { start: 0, size: 0, kind: 0, _pad: 0 }; 256];
            let (info, n) = read_handoff(&Blob(bytes), BASE, 1 << 40, &mut regions)
                .unwrap_or_else(|e| panic!("{file}: kernel adapter rejected a loader-built object: {e:?}"));
            assert_eq!(n, nregions);
            let mut out = [Interval::EMPTY; MAX_OUT];
            let boot = crate::boot_foundation::ValidatedBoot::validate(&info, &regions[..n], &mut out)
                .unwrap_or_else(|e| panic!("{file}: foundation rejected a loader-built map: {e:?}"));
            assert!(boot.usable_ranges().count() >= 1);
        }
    }
    assert!(checked >= 20, "manifest too small: {checked}");
    assert!(valid >= 2);
}

//! Validated, bounded catalog of user-space service ELF images.
//!
//! The catalog is metadata only: D5 remains responsible for loading and owning each process.
//! Entries borrow immutable image bytes and carry the startup argument and K-Service restart
//! policy. No filesystem, dynamic allocation, syscall ABI, or boot-path dependency is introduced.

use crate::elf::{Error as ElfError, validate};

pub const MAX_SERVICE_IMAGE_NAME: usize = 16;
pub const MAX_SERVICE_IMAGE_SEGMENTS: usize = 16;
pub const X86_64_ELF_MACHINE: u16 = 62;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogError {
    Empty,
    Full,
    InvalidName,
    DuplicateName,
    InvalidElf(ElfError),
}

#[derive(Debug, Clone, Copy)]
pub struct ServiceImage<'a> {
    name: &'a [u8],
    image: &'a [u8],
    user_arg: u64,
    restart: super::RestartPolicy,
}

impl<'a> ServiceImage<'a> {
    pub const fn new(
        name: &'a [u8],
        image: &'a [u8],
        user_arg: u64,
        restart: super::RestartPolicy,
    ) -> Self {
        Self {
            name,
            image,
            user_arg,
            restart,
        }
    }

    pub const fn name(&self) -> &'a [u8] {
        self.name
    }
    pub const fn image(&self) -> &'a [u8] {
        self.image
    }
    pub const fn user_arg(&self) -> u64 {
        self.user_arg
    }
    pub const fn restart_policy(&self) -> super::RestartPolicy {
        self.restart
    }
}

pub struct ServiceImageCatalog<'a, const N: usize> {
    entries: [Option<ServiceImage<'a>>; N],
    len: usize,
}

impl<'a, const N: usize> ServiceImageCatalog<'a, N> {
    /// Validates every name and ELF before making the catalog available to a launcher.
    /// Names use the same restricted alphabet and length as the D6 service directory.
    pub fn new(entries: [Option<ServiceImage<'a>>; N]) -> Result<Self, CatalogError> {
        let mut len = 0usize;
        for (index, entry) in entries.iter().enumerate() {
            let Some(entry) = entry else { continue };
            if entry.name.is_empty()
                || entry.name.len() > MAX_SERVICE_IMAGE_NAME
                || !entry.name.iter().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || matches!(*byte, b'.' | b'_' | b'-')
                })
            {
                return Err(CatalogError::InvalidName);
            }
            if entries[..index]
                .iter()
                .flatten()
                .any(|previous| previous.name == entry.name)
            {
                return Err(CatalogError::DuplicateName);
            }
            if entry.image.is_empty() {
                return Err(CatalogError::InvalidElf(ElfError::Truncated));
            }
            validate(entry.image).map_err(CatalogError::InvalidElf)?;
            len = len.checked_add(1).ok_or(CatalogError::Full)?;
        }
        if len == 0 {
            return Err(CatalogError::Empty);
        }
        Ok(Self { entries, len })
    }

    pub fn get(&self, name: &[u8]) -> Option<&ServiceImage<'a>> {
        self.entries[..N]
            .iter()
            .flatten()
            .find(|entry| entry.name == name)
    }

    pub const fn len(&self) -> usize {
        self.len
    }
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_elf() -> std::vec::Vec<u8> {
        let mut bytes = std::vec![0u8; 0x1001];
        bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        bytes[16..18].copy_from_slice(&2u16.to_le_bytes());
        bytes[18..20].copy_from_slice(&X86_64_ELF_MACHINE.to_le_bytes());
        bytes[20..24].copy_from_slice(&1u32.to_le_bytes());
        bytes[24..32].copy_from_slice(&0x400000u64.to_le_bytes());
        bytes[32..40].copy_from_slice(&64u64.to_le_bytes());
        bytes[52..54].copy_from_slice(&64u16.to_le_bytes());
        bytes[54..56].copy_from_slice(&56u16.to_le_bytes());
        bytes[56..58].copy_from_slice(&1u16.to_le_bytes());
        bytes[64..68].copy_from_slice(&1u32.to_le_bytes());
        bytes[68..72].copy_from_slice(&5u32.to_le_bytes());
        bytes[72..80].copy_from_slice(&0x1000u64.to_le_bytes());
        bytes[80..88].copy_from_slice(&0x400000u64.to_le_bytes());
        bytes[96..104].copy_from_slice(&1u64.to_le_bytes());
        bytes[104..112].copy_from_slice(&0x1000u64.to_le_bytes());
        bytes[0x1000] = 0xC3;
        bytes[112..120].copy_from_slice(&1u64.to_le_bytes());
        bytes
    }

    #[test]
    fn validates_and_resolves_named_image_metadata() {
        let image = valid_elf();
        let catalog = ServiceImageCatalog::<2>::new([
            Some(ServiceImage::new(
                b"echo",
                &image,
                0xB,
                super::super::RestartPolicy::Never,
            )),
            None,
        ])
        .unwrap();
        let entry = catalog.get(b"echo").unwrap();
        assert_eq!(catalog.len(), 1);
        assert_eq!(entry.user_arg(), 0xB);
        assert_eq!(entry.image(), image.as_slice());
        assert!(catalog.get(b"missing").is_none());
    }

    #[test]
    fn rejects_duplicate_and_invalid_names() {
        let image = valid_elf();
        let duplicate = ServiceImageCatalog::<2>::new([
            Some(ServiceImage::new(
                b"echo",
                &image,
                1,
                super::super::RestartPolicy::Never,
            )),
            Some(ServiceImage::new(
                b"echo",
                &image,
                2,
                super::super::RestartPolicy::Never,
            )),
        ]);
        assert!(matches!(duplicate, Err(CatalogError::DuplicateName)));
        let invalid = ServiceImageCatalog::<1>::new([Some(ServiceImage::new(
            b"Echo",
            &image,
            1,
            super::super::RestartPolicy::Never,
        ))]);
        assert!(matches!(invalid, Err(CatalogError::InvalidName)));
    }

    #[test]
    fn rejects_malformed_elf_and_empty_catalog() {
        let malformed = [0u8; 64];
        let invalid = ServiceImageCatalog::<1>::new([Some(ServiceImage::new(
            b"bad",
            &malformed,
            0,
            super::super::RestartPolicy::Never,
        ))]);
        assert!(matches!(invalid, Err(CatalogError::InvalidElf(_))));
        assert!(matches!(
            ServiceImageCatalog::<1>::new([None]),
            Err(CatalogError::Empty)
        ));
    }
}

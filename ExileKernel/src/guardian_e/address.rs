use super::error::{Error, Result};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IpAddress {
    V4([u8; 4]),
    V6([u8; 16]),
}
impl IpAddress {
    pub const fn same_family(self, o: Self) -> bool {
        matches!(
            (self, o),
            (Self::V4(_), Self::V4(_)) | (Self::V6(_), Self::V6(_))
        )
    }
    pub const fn is_unspecified(self) -> bool {
        match self {
            Self::V4(a) => a[0] == 0 && a[1] == 0 && a[2] == 0 && a[3] == 0,
            Self::V6(a) => {
                let mut i = 0;
                while i < 16 {
                    if a[i] != 0 {
                        return false;
                    }
                    i += 1
                }
                true
            }
        }
    }
}
pub fn checked_slice(b: &[u8], s: usize, n: usize) -> Result<&[u8]> {
    let e = s.checked_add(n).ok_or(Error::InvalidLength)?;
    b.get(s..e).ok_or(Error::Truncated)
}
